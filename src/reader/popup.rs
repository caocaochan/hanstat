//! The dictionary popup: the word under the pointer (with Shift held, by
//! default) looked up in the imported Yomitan dictionaries on the lookup
//! thread, highlighted on the page, and its entries shown in a popup beside
//! it.
//!
//! A lookup is asked when the pointer reaches a new character; the frame
//! that asks waits a few milliseconds for the answer (lookups take about
//! 0.1 ms), so the popup shows in the same frame.
//!
//! Entries are grouped by headword and reading; under each, every
//! dictionary's glossaries in a bar that opens and closes (the first three
//! open). Words in the popup can be looked up the same way, or by clicking a
//! cross-reference: a child popup opens beside them, up to [`MAX_LEVELS`].

use super::anki::{Cards, Sentence, Source, Status, Typed};
use super::layout::Params;
use super::render::Renderer;
use super::theme::{self, Theme};
use super::tree::LinkTarget;
use eframe::egui::{self, Color32, Pos2, Rect, RichText, Sense, Vec2, pos2, vec2};
use hanstat::dict::hangul;
use hanstat::dict::lookup::{DictInfo, Group, Lookup};
use hanstat::dict::service::{BookWord, Reply, Service, WordEnds};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The key held to look up the word under the pointer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LookupKey {
    #[default]
    Shift,
    Ctrl,
    Alt,
    /// None: the pointer rests on a word a moment.
    None,
}

impl LookupKey {
    pub const ALL: [LookupKey; 4] = [
        LookupKey::Shift,
        LookupKey::Ctrl,
        LookupKey::Alt,
        LookupKey::None,
    ];

    pub fn held(self, m: &egui::Modifiers) -> bool {
        match self {
            LookupKey::Shift => m.shift,
            LookupKey::Ctrl => m.ctrl || m.mac_cmd,
            LookupKey::Alt => m.alt,
            LookupKey::None => true,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            LookupKey::Shift => "Shift",
            LookupKey::Ctrl => "Ctrl",
            LookupKey::Alt => "Alt",
            LookupKey::None => "No key (rest on the word)",
        }
    }
}

fn popup_theme_before() -> String {
    "catppuccin-mocha".to_owned()
}

/// RGB colours for tones 1–4.
pub type ToneColors = [[u8; 3]; 4];

/// Settings for the popup dictionary (everywhere in the app and reader),
/// saved in `popup_dictionary.json` in [`hanstat::models::app_dir`] (migrated
/// from `reader.json` on first load if needed).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PopupSettings {
    /// The key held to look up the word under the pointer.
    pub lookup_key: LookupKey,
    /// With no key: how long the pointer rests on a word before it is
    /// looked up, in milliseconds.
    pub scan_delay_ms: u32,
    /// Close the popup when the pointer, with the key held, moves off the
    /// text (onto a margin or a gap between lines) and stays off it for
    /// [`Self::hide_delay_ms`], unless it is on the popup.
    pub auto_hide: bool,
    pub hide_delay_ms: u32,
    /// The frequency list whose ranks order the popup's entries (its id).
    pub freq_sort: Option<String>,
    /// Show frequency ranks in the popup.
    pub show_freq: bool,
    /// Colour the headword's pinyin by tone.
    pub tone_colors: bool,
    /// Colour the headword's characters by tone (either, both or neither).
    pub tone_colors_word: bool,
    /// Custom RGB colours for tones 1–4; `None`: the popup theme's colours.
    pub custom_tone_colors: Option<ToneColors>,
    /// Show how many times you looked the word up in the popup header.
    pub show_lookups: bool,
    /// Show how often the word occurs in this book and the Library.
    pub show_counts: bool,
    /// Look for dictionary updates once a day.
    pub check_updates: bool,
    /// Install dictionary updates found, without asking.
    pub auto_install: bool,
    /// The popup's size as dragged by its corner (width, height of its
    /// entries' area); `None`: the default.
    pub popup_size: Option<[f32; 2]>,
    /// Custom font size in points for the dictionary popup; `None`: automatic.
    pub font_size: Option<f32>,
    /// The dictionary popup's theme: [`SAME_AS_PAGES`] or a theme's id.
    /// Settings saved before there was a choice keep the popup as it was,
    /// Catppuccin Mocha.
    #[serde(default = "popup_theme_before")]
    pub popup_theme: String,
    /// Anki cards from the popup.
    pub anki: super::anki::CardSettings,
}

impl Default for PopupSettings {
    fn default() -> Self {
        PopupSettings {
            lookup_key: LookupKey::Shift,
            scan_delay_ms: DEFAULT_SCAN_DELAY_MS,
            auto_hide: false,
            hide_delay_ms: 0,
            freq_sort: None,
            show_freq: true,
            tone_colors: true,
            tone_colors_word: false,
            custom_tone_colors: None,
            show_lookups: true,
            show_counts: true,
            check_updates: true,
            auto_install: false,
            popup_size: None,
            font_size: None,
            popup_theme: SAME_AS_PAGES.to_owned(),
            anki: super::anki::CardSettings::default(),
        }
    }
}

impl PopupSettings {
    fn path() -> std::path::PathBuf {
        hanstat::models::app_dir().join("popup_dictionary.json")
    }

    fn legacy_path() -> std::path::PathBuf {
        hanstat::models::app_dir().join("reader.json")
    }

    /// Load from `popup_dictionary.json`, falling back to `reader.json` for
    /// users upgrading from when dictionary settings lived in the reader.
    pub fn load() -> Self {
        Self::load_from(&Self::path(), &Self::legacy_path())
    }

    pub(crate) fn load_from(path: &std::path::Path, legacy_path: &std::path::Path) -> Self {
        if path.is_file() {
            hanstat::saver::load_json(path).unwrap_or_default()
        } else if legacy_path.is_file() {
            hanstat::saver::load_json(legacy_path).unwrap_or_default()
        } else {
            Self::default()
        }
    }

    pub fn save(&self) -> Result<(), String> {
        hanstat::saver::write(&Self::path(), serde_json::to_vec_pretty(self).unwrap())
    }
}

/// How long the pointer rests on a word before a lookup with no key, by
/// default (ms).
pub const DEFAULT_SCAN_DELAY_MS: u32 = 150;
/// How long a frame that asked a lookup waits for its answer.
const WAIT: Duration = Duration::from_millis(3);
/// How long a frame may spend building popup entries (at least one is
/// built each frame).
const BUILD_BUDGET: Duration = Duration::from_millis(4);
/// Popups open at once: the page's and two inside it.
pub const MAX_LEVELS: usize = 3;
/// The popup's height by default, in lines of its text.
const DEFAULT_LINES: f32 = 17.5;
/// The popup's width by default, in characters of its text.
const DEFAULT_CHARS: f32 = 32.0;
/// The corner grip that resizes the popup.
const GRIP: f32 = 14.0;

/// Inner padding of the popup frame.
const FRAME_PAD_X: i8 = 16;
const FRAME_PAD_Y: i8 = 14;
/// Total horizontal / vertical overhead of the popup frame (margins + 1 px border each side).
const FRAME_H: f32 = (FRAME_PAD_X as f32) * 2.0 + 2.0;
const FRAME_V: f32 = (FRAME_PAD_Y as f32) * 2.0 + 2.0;
/// Left inset for an open dictionary's body (with a subtle vertical guide).
const BODY_INDENT: f32 = 10.0;

/// A character of the open book: its chapter and index in [`super::tree::Chapter::chars`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spot {
    pub spine: usize,
    pub src: u32,
}

/// A character in any painted egui text shape outside the reader's pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScreenSpot {
    pub key: u64,
    pub char_index: usize,
}

/// Where a lookup came from inside a popup: (level, group, part, character).
type InPopup = (usize, usize, usize, u32);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Origin {
    Page(Spot),
    Screen(ScreenSpot),
    Popup(InPopup),
    Link(usize),
}

struct Asked {
    id: u64,
    origin: Origin,
    /// Where the word is on screen (the new popup goes beside it).
    anchor: Option<Rect>,
    /// On the page: the sentence it is in (for Anki cards).
    sentence: Option<Arc<Sentence>>,
    /// On the page: where the book's word around it starts, if the
    /// segmenter had cut it (asked with it, see [`BookWord`]).
    word_start: Option<u32>,
}

/// One popup.
pub struct Level {
    origin: Origin,
    pub result: Arc<Lookup>,
    /// Where it sits beside (screen).
    anchor: Option<Rect>,
    /// On the page: the sentence its word is in.
    sentence: Option<Arc<Sentence>>,
    /// `<details>` toggled, by (group, part).
    details: HashMap<(usize, usize), HashSet<u32>>,
    /// Dictionary bars toggled from their default, by (group, part).
    bars: HashSet<(usize, usize)>,
    /// Heights of the parts laid out so far (the rest are estimated until
    /// they scroll into view).
    heights: HashMap<(usize, usize), f32>,
    /// `(content_w.to_bits(), size.to_bits(), atlas_epoch)` that `heights` were measured for.
    heights_key: (u32, u32, u64),
    /// Where it was drawn.
    pub rect: Option<Rect>,
    /// Put above the other popups (once, when it first shows).
    raised: bool,
    /// Not drawn yet: it starts scrolled to the top (egui keeps the scroll
    /// of the popup it replaces otherwise).
    fresh: bool,
    /// How far its entries are scrolled.
    #[cfg(test)]
    pub scroll_y: f32,
    /// Where its Anki buttons and its entries' scroll area (the bar at its
    /// right) were drawn.
    #[cfg(test)]
    pub drawn: (Vec<Rect>, Rect),
}

impl Level {
    /// The sentence its word is in (tests).
    #[cfg(test)]
    pub fn sentence_text(&self) -> Option<String> {
        self.sentence.as_ref().map(|s| s.text.iter().collect())
    }
}

#[derive(Default)]
pub(crate) struct DictionarySession(Option<Arc<Mutex<SessionLookup>>>);

struct SessionLookup {
    worker: Service,
    freq_sort: Option<String>,
    loaded: Option<Reply>,
    root: std::path::PathBuf,
    dictionaries: Vec<DictionaryFile>,
}

#[derive(PartialEq, Eq)]
struct DictionaryFile {
    id: String,
    enabled: bool,
    collapsed: bool,
    modified: Option<std::time::SystemTime>,
}

fn dictionary_files(root: &std::path::Path) -> Vec<DictionaryFile> {
    use hanstat::dict::format::{META, Manifest};
    Manifest::load(root)
        .dicts
        .into_iter()
        .map(|d| {
            let modified = std::fs::metadata(root.join(&d.id).join(META))
                .and_then(|m| m.modified())
                .ok();
            DictionaryFile {
                id: d.id,
                enabled: d.enabled,
                collapsed: d.collapsed,
                modified,
            }
        })
        .collect()
}

impl DictionarySession {
    pub(super) fn prefetch(
        &mut self,
        ctx: &egui::Context,
        root: std::path::PathBuf,
        freq_sort: Option<String>,
    ) {
        self.0.get_or_insert_with(|| {
            let ctx = ctx.clone();
            let worker = Service::start(
                root.clone(),
                freq_sort.clone(),
                Arc::new(move || ctx.request_repaint()),
            );
            Arc::new(Mutex::new(SessionLookup {
                worker,
                freq_sort,
                loaded: None,
                dictionaries: dictionary_files(&root),
                root,
            }))
        });
    }
}

pub struct Popup {
    service: Arc<Mutex<SessionLookup>>,
    renderer: Renderer,
    pub dicts: Vec<DictInfo>,
    /// Characters a Chinese lookup reads.
    pub scan_len: usize,
    /// Characters a Korean lookup reads (0: no Korean dictionary).
    pub ko_scan_len: usize,
    pub errors: Vec<String>,
    asked: Option<Asked>,
    pub levels: Vec<Level>,
    /// The page word's box on screen this frame (where the first popup goes).
    pub anchor: Option<Rect>,
    /// The last lookup's time on the lookup thread.
    #[cfg(test)]
    pub last_micros: u64,
    /// With no key: the character the pointer rests on, since when.
    rest: Option<(Origin, f64)>,
    /// With no key: how long the pointer rests before a lookup (seconds).
    pub scan_delay: f64,
    /// Auto-hide: `Some(delay in seconds)` closes the popup once the pointer
    /// has been off the text that long ([`Self::off_text`]); a child popup,
    /// once the pointer has been on its parent, off the parent's text, that
    /// long.
    pub auto_hide: Option<f64>,
    /// Since when, and in which frame last, the pointer was off the text, and
    /// how many popups stay when the count runs out (0: all close).
    off_text: Option<(f64, u64, usize)>,
    /// Time to build and lay out the entries drawn last frame (ms).
    #[cfg(test)]
    pub last_layout_ms: f32,
    /// Lines to scroll the top popup by (↑ ↓), taken when it is drawn.
    pub scroll_lines: i32,
    /// The popup's size (its entries' area: width, height), as dragged by
    /// its corner; `None`: the default. Kept in the reader's settings.
    pub size: Option<Vec2>,
    /// Custom font size in points; `None`: automatic.
    pub font_size: Option<f32>,
    /// Incremented whenever a lookup opens or replaces a popup level.
    pub(super) lookup_rev: u64,
    /// The size was dragged this frame (to save).
    pub size_changed: bool,
    /// The popups' areas exist in egui (see [`Popup::warm`]).
    warmed: bool,
    /// Anki cards: the entries' **+** buttons.
    pub cards: Cards,
    /// The popup's theme as saved: [`SAME_AS_PAGES`] or a theme's id.
    pub theme: String,
    /// Known words: Anki and the word lists merged (the app's), and the
    /// words marked known one by one, as the book wrote them.
    known: [Option<Arc<hanstat::anki::Knowledge>>; 2],
    marked: [Arc<HashSet<String>>; 2],
    /// Marked or unmarked here since `marked` was last set (shown at once,
    /// before the app has saved them).
    marked_here: [HashMap<String, bool>; 2],
    /// Words marked (true) or unmarked here, for the app to save.
    known_toggles: Vec<(String, bool, bool)>,
    /// The app's forced words (names, its user dictionary), as saved.
    forced: [Arc<HashSet<String>>; 2],
    /// Forced or unforced here since `forced` was last set.
    forced_here: [HashMap<String, bool>; 2],
    /// Words forced (true) or unforced here, for the app to save.
    forced_toggles: Vec<(String, bool, bool)>,
    /// The reading and definition typed for words no dictionary has, by
    /// word (kept while the app runs).
    pub typed: HashMap<String, Typed>,
    /// Their text boxes drawn last frame: while one has the keyboard, the
    /// lookup key (Shift for a capital) looks nothing up on the page.
    typed_ids: Vec<egui::Id>,
    /// Where those boxes were drawn last frame (reading, definition).
    #[cfg(test)]
    pub typed_rects: Vec<Rect>,
    /// Colour the headword's pinyin by tone, and its characters too (the
    /// settings).
    pub tone_colors: bool,
    pub tone_colors_word: bool,
    /// Custom colours for tones 1–4; `None`: the popup theme's colours.
    pub custom_tone_colors: Option<ToneColors>,
    /// Show the lookup count and the book/Library counts (the settings).
    pub show_lookups: bool,
    pub show_counts: bool,
    /// The graded lists whose levels the header shows (the ones in use).
    pub level_lists: Vec<hanstat::known::LevelList>,
    /// How often the Library's books, and the open one, use each word.
    pub lib_counts: Option<Arc<super::word_info::WordCounts>>,
    pub book_counts: Option<Arc<super::word_info::WordCounts>>,
    pub counts_korean: bool,
    /// Words looked up on the page (the first entry's, as the book wrote
    /// it), for the reader to count ([`crate::reading_stats::looked_up`]).
    looked_up: Vec<(String, bool)>,
    /// The page lookup shown now: its [`Self::lookup_rev`], since when, and
    /// whether it was counted (once shown [`DWELL`] seconds).
    dwell: Option<(u64, f64, bool)>,
    /// Entries are built (about a millisecond each) until this time in a
    /// frame, and at least one a frame; the rest keep their estimated room
    /// and are built in the frames after.
    build_until: std::time::Instant,
    /// Entries built so far this frame.
    built: usize,
}

/// The text a lookup reads from `src`: up to `max` characters, stopping at a
/// block's end, a space or punctuation (a name's middle dot `·` goes on).
/// Korean text goes on over a single space before a syllable, for phrases
/// written apart (가격 인상). Empty if the character itself is nothing to
/// look up.
pub fn scan_text(chars: &[char], src: usize, max: usize) -> String {
    let ok = |c: char| {
        if c == '·' || c == '・' {
            return true;
        }
        if c == '\0' || c.is_whitespace() {
            return false;
        }
        use unicode_general_category::{GeneralCategory as G, get_general_category};
        !matches!(
            get_general_category(c),
            G::ConnectorPunctuation
                | G::DashPunctuation
                | G::OpenPunctuation
                | G::ClosePunctuation
                | G::InitialPunctuation
                | G::FinalPunctuation
                | G::OtherPunctuation
                | G::MathSymbol
                | G::Control
        )
    };
    let korean = match chars.get(src) {
        Some(&c) if ok(c) && c != '·' && c != '・' => hangul::is_hangul(c),
        _ => return String::new(),
    };
    let max = max.max(1);
    let mut out = String::new();
    for (i, &c) in chars.iter().enumerate().skip(src).take(max) {
        let space_in_phrase = korean
            && c == ' '
            && chars[i - 1] != ' '
            && chars.get(i + 1).copied().is_some_and(hangul::is_syllable)
            && i + 1 < src + max;
        if !ok(c) && !space_in_phrase {
            break;
        }
        out.push(c);
    }
    out
}

/// `PopupSettings::popup_theme` for a popup matching the app or reader theme.
pub const SAME_AS_PAGES: &str = "pages";

/// The fallback theme when `choice` is [`SAME_AS_PAGES`]: the reader's page
/// theme while the reader is open, or Catppuccin Mocha / Latte to match the
/// main app's dark or light mode outside the reader.
pub fn default_theme(ctx: &egui::Context, in_reader: bool) -> Theme {
    if in_reader {
        (*theme::get(ctx)).clone()
    } else if crate::palette::dark() {
        theme::THEMES[theme::index("catppuccin-mocha")].clone()
    } else {
        theme::THEMES[theme::index("catppuccin-latte")].clone()
    }
}

/// The theme the popup is drawn in: the one saved as `choice`, or the
/// matching app/reader theme (for [`SAME_AS_PAGES`], or a theme removed since).
pub fn popup_theme_for(ctx: &egui::Context, choice: &str, in_reader: bool) -> Theme {
    if choice == SAME_AS_PAGES {
        default_theme(ctx, in_reader)
    } else {
        theme::find(ctx, choice).unwrap_or_else(|| default_theme(ctx, in_reader))
    }
}

/// The theme the popup is drawn in inside the reader.
#[cfg(test)]
pub fn popup_theme(ctx: &egui::Context, choice: &str) -> Theme {
    popup_theme_for(ctx, choice, true)
}

/// The popup's colours, from a reader theme. Its fills are the theme's page,
/// desk and bar, and three surfaces of its text over its page at 11, 22 and
/// 33 % (Catppuccin's surface0–2 are its text over its base at about those,
/// so the Catppuccin themes get their own surfaces). Its text and accents are
/// the theme's, unchanged; the themes have no green, so an added card's ✔ is
/// their cyan (the closest hue they have).
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Look {
    pub dark: bool,
    /// The popup.
    pub base: Color32,
    /// Behind scroll bars.
    pub crust: Color32,
    /// Behind a greyed-out button.
    pub mantle: Color32,
    /// Badges and buttons; hovered; rules, a grip at rest.
    pub surface0: Color32,
    pub surface1: Color32,
    pub surface2: Color32,
    /// Subtle outer frame and pill borders.
    pub border: Color32,
    /// Hairline dividers and open-section guide rail.
    pub divider: Color32,
    /// Collapsible dictionary header bar fill (rest and hover).
    pub section: Color32,
    pub section_hover: Color32,
    /// The dictionaries' bars, separators.
    pub faint: Color32,
    /// Readings, tags, the Anki button.
    pub subtle: Color32,
    /// The headword.
    pub text: Color32,
    /// The glossaries.
    pub ink: Color32,
    pub link: Color32,
    /// A word looked up in the popup (see-through).
    pub yellow: Color32,
    /// Frequency ranks, a card that can be added.
    pub teal: Color32,
    /// A card added.
    pub green: Color32,
    pub red: Color32,
    pub orange: Color32,
    /// Pinyin tones 1–4 and neutral: the theme's red, orange, green and
    /// blue (as its word marks have them) and its secondary text.
    pub tones: [Color32; 5],
}

impl Look {
    pub fn of(t: &Theme) -> Look {
        let surface = |a| theme::mix(t.text, t.page, a);
        let dark = t.dark;
        Look {
            dark,
            base: t.page,
            crust: t.desk,
            mantle: t.bar,
            surface0: surface(if dark { 0.10 } else { 0.08 }),
            surface1: surface(if dark { 0.18 } else { 0.15 }),
            surface2: surface(if dark { 0.30 } else { 0.26 }),
            border: surface(if dark { 0.17 } else { 0.14 }),
            divider: surface(if dark { 0.12 } else { 0.10 }),
            section: surface(if dark { 0.055 } else { 0.045 }),
            section_hover: surface(if dark { 0.105 } else { 0.085 }),
            faint: t.muted,
            subtle: t.subtle,
            text: t.text,
            ink: t.ink,
            link: t.accent,
            yellow: t.yellow,
            teal: t.cyan,
            green: t.cyan,
            red: t.red,
            orange: t.orange,
            tones: [t.words[0], t.orange, t.words[4], t.words[1], t.subtle],
        }
    }

    /// Replace the theme's tone colours with the user's, if they chose any.
    pub fn with_custom_tones(mut self, custom: Option<ToneColors>) -> Self {
        if let Some(colors) = custom {
            self.tones[..4].copy_from_slice(&colors.map(|[r, g, b]| Color32::from_rgb(r, g, b)));
        }
        self
    }

    /// egui's widgets in the popup (scroll bars, the bars that open and close).
    fn visuals(&self) -> egui::Visuals {
        let mut v = if self.dark {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        };
        v.override_text_color = Some(self.text);
        v.panel_fill = self.base;
        v.window_fill = self.base;
        v.extreme_bg_color = self.crust;
        v.faint_bg_color = self.mantle;
        v.hyperlink_color = self.link;
        v.selection.bg_fill = self.link.gamma_multiply(0.35);
        for (w, c) in [
            (&mut v.widgets.inactive, self.surface0),
            (&mut v.widgets.hovered, self.surface1),
            (&mut v.widgets.active, self.surface2),
            (&mut v.widgets.open, self.surface1),
        ] {
            w.bg_fill = c;
            w.weak_bg_fill = c;
            w.fg_stroke = egui::Stroke::new(1.0, self.subtle);
        }
        v.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, self.surface0);
        v.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0, self.text);
        v
    }

    /// The word a child popup was opened for.
    fn child_mark(&self) -> Color32 {
        // As the page marks the word looked up: a little stronger on light.
        self.yellow
            .gamma_multiply(if self.dark { 0.3 } else { 0.38 })
    }
}

/// An entry's Anki button, as drawn.
enum CardButton<'a> {
    /// No deck or note type yet: it opens the setup.
    Setup {
        korean: bool,
    },
    Status(Option<&'a Status>),
}

/// An entry's ✓ (known) button, as drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
enum KnownButton {
    Unknown,
    /// Marked known by the user (a click unmarks it).
    Marked,
    /// Known from Anki or a word list (a level, a list, a book read). A click
    /// marks a word list's word not known; Anki's can't be changed here.
    From(KnownStatus),
}

impl KnownButton {
    /// Whether a click does anything: not on a word Anki knows.
    fn clickable(self) -> bool {
        !matches!(self, KnownButton::From(s) if s != KnownStatus::Listed)
    }
}

type KnownStatus = hanstat::anki::Status;

/// Where `word` stands: marked or unmarked here (not saved yet) first, then
/// the user's own marks, then Anki and the word lists.
fn known_of(
    here: &HashMap<String, bool>,
    marked: &HashSet<String>,
    known: Option<&hanstat::anki::Knowledge>,
    word: &str,
) -> KnownButton {
    if let Some(&on) = here.get(word) {
        return if on {
            KnownButton::Marked
        } else {
            KnownButton::Unknown
        };
    }
    if marked.contains(word) {
        return KnownButton::Marked;
    }
    match known.map(|k| k.word(word)) {
        Some(s) if s.is_known() => KnownButton::From(s),
        _ => KnownButton::Unknown,
    }
}

/// The text of the book (or popup) an entry matched: what is marked known,
/// as the book wrote it (not the dictionary's headword).
fn book_word(l: &Lookup, g: &hanstat::dict::lookup::Group) -> String {
    if g.is_korean() {
        g.headword.clone()
    } else {
        g.book_word(&l.text)
    }
}

/// A click on an entry's Anki button.
enum CardClick {
    Add(usize),
    Browse(i64),
    /// Set up cards for Korean words (else Chinese).
    Setup(bool),
}

impl Popup {
    pub fn new(
        ctx: &egui::Context,
        freq_sort: Option<String>,
        session: &mut DictionarySession,
    ) -> Popup {
        session.prefetch(ctx, hanstat::dict::root(), freq_sort.clone());
        let mut popup = Self::with_service(ctx, session.0.as_ref().unwrap().clone());
        let loaded = {
            let mut service = popup.service.lock().unwrap();
            let dictionaries = dictionary_files(&service.root);
            if freq_sort != service.freq_sort || dictionaries != service.dictionaries {
                service.worker.reload(freq_sort.clone());
                service.freq_sort = freq_sort;
                service.dictionaries = dictionaries;
            }
            service.loaded.clone()
        };
        if let Some(reply) = loaded {
            popup.take(reply);
        }
        popup.poll();
        popup
    }

    #[cfg(test)]
    pub(super) fn with_root(
        ctx: &egui::Context,
        freq_sort: Option<String>,
        root: std::path::PathBuf,
    ) -> Popup {
        let mut session = DictionarySession::default();
        session.prefetch(ctx, root, freq_sort);
        Self::with_service(ctx, session.0.unwrap())
    }

    fn with_service(ctx: &egui::Context, service: Arc<Mutex<SessionLookup>>) -> Popup {
        let c2 = ctx.clone();
        Popup {
            cards: Cards::new(Arc::new(move || c2.request_repaint())),
            service,
            renderer: Renderer::new(),
            dicts: Vec::new(),
            scan_len: 0,
            ko_scan_len: 0,
            errors: Vec::new(),
            asked: None,
            levels: Vec::new(),
            anchor: None,
            #[cfg(test)]
            last_micros: 0,
            rest: None,
            scan_delay: f64::from(DEFAULT_SCAN_DELAY_MS) / 1000.0,
            auto_hide: None,
            off_text: None,
            #[cfg(test)]
            last_layout_ms: 0.0,
            scroll_lines: 0,
            size: None,
            font_size: None,
            lookup_rev: 0,
            size_changed: false,
            warmed: false,
            build_until: std::time::Instant::now(),
            built: 0,
            theme: SAME_AS_PAGES.to_owned(),
            known: Default::default(),
            marked: Default::default(),
            marked_here: Default::default(),
            known_toggles: Vec::new(),
            forced: Default::default(),
            forced_here: Default::default(),
            forced_toggles: Vec::new(),
            typed: HashMap::new(),
            typed_ids: Vec::new(),
            #[cfg(test)]
            typed_rects: Vec::new(),
            tone_colors: true,
            tone_colors_word: false,
            custom_tone_colors: None,
            show_lookups: true,
            show_counts: true,
            level_lists: vec![hanstat::known::LevelList::Hsk],
            lib_counts: None,
            book_counts: None,
            counts_korean: false,
            looked_up: Vec::new(),
            dwell: None,
        }
    }

    /// The app's known words, each frame: what the ✓ buttons show.
    pub fn set_known(
        &mut self,
        korean: bool,
        known: Option<Arc<hanstat::anki::Knowledge>>,
        marked: Arc<HashSet<String>>,
    ) {
        let slot = usize::from(korean);
        if !Arc::ptr_eq(&marked, &self.marked[slot]) {
            self.marked_here[slot].clear();
        }
        self.known[slot] = known;
        self.marked[slot] = marked;
    }

    /// Where `word` (as the book wrote it) stands, for its ✓ button.
    fn known_state(&self, word: &str, korean: bool) -> KnownButton {
        let slot = usize::from(korean);
        known_of(
            &self.marked_here[slot],
            &self.marked[slot],
            self.known[slot].as_deref(),
            word,
        )
    }

    /// Mark `word` known (or unmark it): shown at once, saved by the app.
    fn toggle_known(&mut self, word: String, korean: bool) {
        let state = self.known_state(&word, korean);
        if !state.clickable() {
            return;
        }
        let on = state == KnownButton::Unknown;
        self.marked_here[usize::from(korean)].insert(word.clone(), on);
        self.known_toggles.push((word, on, korean));
    }

    /// A: the top popup's first entry's ✓ button.
    pub fn toggle_first_known(&mut self) {
        let Some(l) = self.levels.last() else { return };
        let Some(g) = l.result.groups.first() else {
            return;
        };
        let w = book_word(&l.result, g);
        if !w.is_empty() {
            self.toggle_known(w, g.is_korean());
        }
    }

    /// The words marked or unmarked since last asked.
    pub fn take_known_toggles(&mut self) -> Vec<(String, bool, bool)> {
        std::mem::take(&mut self.known_toggles)
    }

    /// The app's forced words, each frame: what the name buttons show.
    pub fn set_forced(&mut self, korean: bool, forced: Arc<HashSet<String>>) {
        let slot = usize::from(korean);
        if !Arc::ptr_eq(&forced, &self.forced[slot]) {
            self.forced_here[slot].clear();
        }
        self.forced[slot] = forced;
    }

    /// Whether `word` (as the book wrote it) is forced: changed here (not
    /// saved yet) first, then the app's list.
    fn is_forced(&self, word: &str, korean: bool) -> bool {
        let slot = usize::from(korean);
        self.forced_here[slot]
            .get(word)
            .copied()
            .unwrap_or_else(|| self.forced[slot].contains(word))
    }

    /// Force `word` as one word, a name (or stop forcing it): shown at
    /// once, saved by the app.
    fn toggle_forced(&mut self, word: String, korean: bool) {
        let on = !self.is_forced(&word, korean);
        self.forced_here[usize::from(korean)].insert(word.clone(), on);
        self.forced_toggles.push((word, on, korean));
    }

    /// N: the top popup's first entry's name button.
    pub fn toggle_first_forced(&mut self) {
        let Some(l) = self.levels.last() else { return };
        let Some(g) = l.result.groups.first() else {
            return;
        };
        let w = book_word(&l.result, g);
        if !w.is_empty() && g.is_whole() {
            self.toggle_forced(w, g.is_korean());
        }
    }

    /// The words forced or unforced since last asked.
    pub fn take_forced_toggles(&mut self) -> Vec<(String, bool, bool)> {
        std::mem::take(&mut self.forced_toggles)
    }

    pub fn has_terms(&self) -> bool {
        self.scan_len > 0 || self.ko_scan_len > 0
    }

    /// The dictionaries have been read at least once: [`Popup::dicts`] is
    /// what is installed.
    pub fn dicts_known(&self) -> bool {
        self.service.lock().unwrap().loaded.is_some()
    }

    /// Characters a lookup of `chars` from `src` reads: Korean text has its
    /// own dictionaries and length. 0: no dictionary for it.
    pub fn scan_len_at(&self, chars: &[char], src: usize) -> usize {
        if chars.get(src).copied().is_some_and(hangul::is_hangul) {
            self.ko_scan_len
        } else {
            self.scan_len
        }
    }

    pub fn is_open(&self) -> bool {
        !self.levels.is_empty()
    }

    pub fn close(&mut self) {
        self.levels.clear();
        self.asked = None;
        self.rest = None;
        self.off_text = None;
        self.scroll_lines = 0;
    }

    /// Close the topmost popup (Esc).
    pub fn close_top(&mut self) {
        self.levels.pop();
        self.asked = None;
    }

    pub fn reload(&self, freq_sort: Option<String>) {
        let mut service = self.service.lock().unwrap();
        service.worker.reload(freq_sort.clone());
        service.freq_sort = freq_sort;
        service.dictionaries = dictionary_files(&service.root);
    }

    pub fn unloader(&self) -> hanstat::dict::service::Unloader {
        self.service.lock().unwrap().worker.unloader()
    }

    fn take(&mut self, r: Reply) {
        if matches!(r, Reply::Loaded { .. }) {
            self.service.lock().unwrap().loaded = Some(r.clone());
        }
        match r {
            Reply::Loaded {
                dicts,
                scan_len,
                ko_scan_len,
                errors,
            } => {
                self.renderer.set_dicts(&dicts);
                self.cards.set_dicts(&dicts);
                self.dicts = dicts;
                self.scan_len = scan_len;
                self.ko_scan_len = ko_scan_len;
                self.errors = errors;
                // The popups' dictionary numbers are stale. A lookup asked
                // meanwhile is answered from the new list: it stays.
                self.levels.clear();
            }
            Reply::Lookup {
                id,
                result,
                micros,
                at_word_start,
            } => {
                #[cfg(test)]
                {
                    self.last_micros = micros;
                }
                #[cfg(not(test))]
                let _ = micros;
                let Some(a) = &self.asked else { return };
                if a.id != id {
                    return;
                }
                // Nothing there: the popups stay as they were.
                if result.matched() == 0 {
                    return;
                }
                let level = match a.origin {
                    Origin::Page(_) | Origin::Screen(_) => 0,
                    Origin::Popup((l, ..)) | Origin::Link(l) => l + 1,
                };
                if level >= MAX_LEVELS || level > self.levels.len() {
                    return;
                }
                self.levels.truncate(level);
                // The book's word no dictionary has, from its first character
                // (the pointer may be inside it): its entries, highlight and
                // sentence start there.
                let (origin, sentence) = match (a.origin, a.word_start) {
                    (Origin::Page(s), Some(start)) if at_word_start && start < s.src => {
                        let back = (s.src - start) as usize;
                        let sentence = a.sentence.as_ref().map(|x| {
                            Arc::new(Sentence {
                                text: x.text.clone(),
                                at: x.at.saturating_sub(back),
                            })
                        });
                        (Origin::Page(Spot { src: start, ..s }), sentence)
                    }
                    _ => (a.origin, a.sentence.clone()),
                };
                // A channel send: Anki is asked on the cards' thread.
                self.cards.check(level, &result, sentence.as_ref());
                self.levels.push(Level {
                    origin,
                    result,
                    anchor: a.anchor,
                    sentence,
                    details: HashMap::new(),
                    bars: HashSet::new(),
                    heights: HashMap::new(),
                    heights_key: (0, 0, 0),
                    rect: None,
                    raised: false,
                    fresh: true,
                    #[cfg(test)]
                    scroll_y: 0.0,
                    #[cfg(test)]
                    drawn: (Vec::new(), Rect::NOTHING),
                });
                self.lookup_rev = self.lookup_rev.wrapping_add(1);
            }
        }
    }

    /// Take in the lookup thread's answers (and the Anki thread's).
    pub fn poll(&mut self) {
        loop {
            let reply = self.service.lock().unwrap().worker.try_recv();
            let Some(r) = reply else { break };
            self.take(r);
        }
        self.cards.poll();
    }

    /// The Anki card settings as now; if they changed, the open popups'
    /// words are checked again.
    pub fn sync_cards(&mut self, s: &super::anki::CardSettings) {
        let korean_ready = s.enabled && s.ready(true);
        let korean_was_ready = self.cards.shown() && self.cards.cfg.ready(true);
        if self.cards.set_settings(s) {
            if korean_ready
                && !korean_was_ready
                && self.levels.first().is_some_and(|level| {
                    matches!(level.origin, Origin::Page(_) | Origin::Screen(_))
                        && level.sentence.is_none()
                        && level.result.groups.first().is_some_and(Group::is_korean)
                })
            {
                // Look up the word again so the first card has its sentence.
                self.close();
                return;
            }
            for (i, l) in self.levels.iter().enumerate() {
                self.cards.check(i, &l.result, l.sentence.as_ref());
            }
        }
    }

    /// Ask a lookup and wait briefly for it (usually answered at once, so
    /// the popup shows this frame). Answers to earlier lookups may come first.
    fn ask(
        &mut self,
        text: String,
        origin: Origin,
        anchor: Option<Rect>,
        sentence: Option<Arc<Sentence>>,
    ) {
        self.ask_word(text, origin, anchor, sentence, None, None);
    }

    /// [`Popup::ask`], with the book's word around the pointer: `(where it
    /// starts, the text from there and its length)`, and where the words
    /// from the pointer on end (for words written apart).
    fn ask_word(
        &mut self,
        text: String,
        origin: Origin,
        anchor: Option<Rect>,
        sentence: Option<Arc<Sentence>>,
        word: Option<(u32, BookWord)>,
        ends: Option<WordEnds>,
    ) {
        let word_start = word.as_ref().map(|w| w.0);
        let id = self
            .service
            .lock()
            .unwrap()
            .worker
            .lookup_word(text, word.map(|w| w.1), ends);
        self.asked = Some(Asked {
            id,
            origin,
            anchor,
            sentence,
            word_start,
        });
        // Polled, not `recv_timeout`: a timed wait on Windows lasts a whole
        // timer tick (~15.6 ms) when the answer is slower than `WAIT`.
        let deadline = std::time::Instant::now() + WAIT;
        loop {
            let reply = self.service.lock().unwrap().worker.try_recv();
            let Some(r) = reply else {
                if std::time::Instant::now() >= deadline {
                    break;
                }
                std::thread::yield_now();
                continue;
            };
            let answered = matches!(&r, Reply::Lookup { id: got, .. } if *got == id);
            self.take(r);
            if answered {
                break;
            }
        }
    }

    /// With no key, a lookup waits until the pointer rests: `true` once it has.
    fn rested(&mut self, origin: Origin, key: LookupKey, now: f64, ctx: &egui::Context) -> bool {
        if key != LookupKey::None {
            return true;
        }
        match self.rest {
            Some((o, since)) if o == origin => {
                if now - since < self.scan_delay {
                    ctx.request_repaint_after(Duration::from_secs_f64(
                        self.scan_delay - (now - since) + 0.005,
                    ));
                    return false;
                }
                true
            }
            _ if self.scan_delay <= 0.0 => true,
            _ => {
                self.rest = Some((origin, now));
                ctx.request_repaint_after(Duration::from_secs_f64(self.scan_delay + 0.005));
                false
            }
        }
    }

    /// The pointer, with the lookup key held, is where text could be looked
    /// up but on none (a margin, a gap between lines), and not on a popup.
    /// With auto-hide on, the popup closes once that has lasted its delay;
    /// any frame in between (on text, on the popup, key let go) starts the
    /// count again.
    pub fn off_text(&mut self, now: f64, ctx: &egui::Context) {
        self.count_off(0, now, ctx);
    }

    /// Auto-hide's count: once it has run for the delay, every popup above
    /// the first `keep` closes. The count goes on only while it is called in
    /// consecutive frames with the same `keep`.
    fn count_off(&mut self, keep: usize, now: f64, ctx: &egui::Context) {
        let Some(delay) = self.auto_hide else {
            return;
        };
        if self.levels.len() <= keep || self.typing(ctx) {
            self.off_text = None;
            return;
        }
        let frame = ctx.cumulative_frame_nr();
        let since = match self.off_text {
            Some((since, f, k)) if f + 1 >= frame && k == keep => since,
            _ => now,
        };
        self.off_text = Some((since, frame, keep));
        let left = delay - (now - since);
        if left <= 0.0 {
            if keep == 0 {
                self.close();
            } else {
                self.levels.truncate(keep);
                self.asked = None;
                self.off_text = None;
            }
            ctx.request_repaint();
        } else {
            ctx.request_repaint_after(Duration::from_secs_f64(left + 0.005));
        }
    }

    fn asked_for(&self, origin: Origin) -> bool {
        self.asked.as_ref().is_some_and(|a| a.origin == origin)
    }

    /// The pointer is on `spot` of the page with the lookup key held (`chars`
    /// its chapter's text; `word`: the characters of the word there, as the
    /// book's segmenter cut it, if it has). Asks a lookup when the text there
    /// is new, or when the word was cut since. If no dictionary has the word
    /// and the pointer is at its first character, the popup shows the whole
    /// word as an entry of its own; farther inside, it shows the character.
    pub fn point(
        &mut self,
        spot: Spot,
        ch: &super::tree::Chapter,
        key: LookupKey,
        now: f64,
        ctx: &egui::Context,
        word: Option<super::words::WordHere>,
    ) {
        if self.typing(ctx) {
            return;
        }
        let chars = &ch.chars;
        self.off_text = None;
        let origin = Origin::Page(spot);
        let word =
            word.filter(|w| w.range.contains(&spot.src) && w.range.end as usize <= chars.len());
        let again = word.is_some()
            && self
                .asked
                .as_ref()
                .is_some_and(|a| a.origin == origin && a.word_start.is_none());
        if !self.has_terms()
            || (self.asked_for(origin) && !again)
            || !self.rested(origin, key, now, ctx)
        {
            return;
        }
        let base = self.scan_len_at(chars, spot.src as usize);
        if base == 0 {
            return;
        }
        // Far enough for a word written apart once the words are cut.
        let scan = if word.is_some() {
            base.max(hanstat::dict::split::SCAN)
        } else {
            base
        };
        let text = scan_text(chars, spot.src as usize, scan);
        if !text.is_empty() {
            // The sentence only if cards are made (a scan of a few hundred
            // characters at most).
            let sentence = (self.cards.shown() && self.cards.cfg.ready(ch.korean))
                .then(|| super::anki::sentence_in_chapter(ch, spot.src as usize))
                .flatten()
                .map(Arc::new);
            let ends = word.as_ref().map(|w| w.ends.clone());
            let word = word.map(|w| {
                let lemma = w.lemma;
                let w = w.range;
                let len = (w.end - w.start) as usize;
                let word_scan = self.scan_len_at(chars, w.start as usize).max(len);
                let text = scan_text(chars, w.start as usize, word_scan);
                let back = (spot.src - w.start) as usize;
                (
                    w.start,
                    BookWord {
                        text,
                        len,
                        back,
                        lemma,
                    },
                )
            });
            self.ask_word(text, origin, None, sentence, word, ends);
        }
    }

    /// The pointer is on `spot` of a painted UI text shape with the lookup key
    /// held (`chars` its text). Returns `true` if a new lookup was asked.
    pub fn point_screen(
        &mut self,
        spot: ScreenSpot,
        chars: &[char],
        key: LookupKey,
        now: f64,
        ctx: &egui::Context,
    ) -> bool {
        self.off_text = None;
        let origin = Origin::Screen(spot);
        if !self.has_terms() || self.asked_for(origin) || !self.rested(origin, key, now, ctx) {
            return false;
        }
        let scan = self.scan_len_at(chars, spot.char_index);
        if scan == 0 {
            return false;
        }
        let text = scan_text(chars, spot.char_index, scan);
        if !text.is_empty() {
            let korean = chars
                .get(spot.char_index)
                .copied()
                .is_some_and(hangul::is_hangul);
            let sentence = (self.cards.shown() && self.cards.cfg.ready(korean))
                .then(|| super::anki::sentence_around(chars, spot.char_index, korean))
                .flatten()
                .map(Arc::new);
            self.ask(text, origin, None, sentence);
            return true;
        }
        false
    }

    /// A popup's reading or definition box has the keyboard.
    pub fn typing(&self, ctx: &egui::Context) -> bool {
        !self.typed_ids.is_empty()
            && ctx
                .memory(|m| m.focused())
                .is_some_and(|f| self.typed_ids.contains(&f))
    }

    /// If the root popup came from a screen text lookup, its spot and matched
    /// character count.
    pub fn screen_origin(&self) -> Option<(ScreenSpot, usize)> {
        let l = self.levels.first()?;
        match l.origin {
            Origin::Screen(s) => Some((s, l.result.matched())),
            _ => None,
        }
    }

    /// Show `word`'s entries in the open popup (tests: words picked by hand).
    #[cfg(test)]
    pub fn show_word(&mut self, word: &str) {
        if let Some(origin) = self.levels.first().map(|l| l.origin) {
            self.levels.truncate(1);
            self.ask(word.to_owned(), origin, None, None);
        }
    }

    /// Open every dictionary's bar in the top popup (tests).
    #[cfg(test)]
    pub fn open_all(&mut self) {
        if let Some(l) = self.levels.last_mut() {
            for (gi, g) in l.result.groups.iter().enumerate() {
                for (pi, p) in g.parts.iter().enumerate() {
                    if self.dicts.get(p.dict).is_some_and(|d| d.collapsed) {
                        l.bars.insert((gi, pi));
                    }
                }
            }
        }
    }

    /// The highlighted characters in chapter `spine`: (first, count; a split
    /// word's gap included). Tests; the page draws [`Popup::highlight_spans`].
    #[cfg(test)]
    pub fn highlight(&self, spine: usize) -> Option<(u32, usize)> {
        let l = self.levels.first()?;
        match l.origin {
            Origin::Page(s) if s.spine == spine => Some((s.src, l.result.matched())),
            _ => None,
        }
    }

    /// The highlighted characters in chapter `spine`: the first entry's
    /// word, in two parts if written apart (说了梦话: 说 and 梦话).
    pub fn highlight_spans(&self, spine: usize) -> Vec<std::ops::Range<u32>> {
        let Some(l) = self.levels.first() else {
            return Vec::new();
        };
        match (l.origin, l.result.groups.first()) {
            (Origin::Page(s), Some(g)) if s.spine == spine => g
                .spans()
                .into_iter()
                .map(|r| s.src + r.start as u32..s.src + r.end as u32)
                .collect(),
            _ => Vec::new(),
        }
    }

    /// Whether `p` is on a popup.
    pub fn contains(&self, p: Pos2) -> bool {
        self.levels
            .iter()
            .any(|l| l.rect.is_some_and(|r| r.contains(p)))
    }

    /// egui draws an area it has not seen before invisibly for a frame, to
    /// measure it: done here, off screen, for every popup level, so a real
    /// popup shows in the frame it is asked.
    pub fn warm(&mut self, ctx: &egui::Context) {
        if self.warmed {
            return;
        }
        self.warmed = true;
        for level in 0..MAX_LEVELS {
            egui::Area::new(popup_id(level))
                .order(egui::Order::Foreground)
                .fade_in(false)
                .fixed_pos(pos2(-20_000.0, -20_000.0))
                .sizing_pass(true)
                .show(ctx, |ui| {
                    ui.allocate_space(vec2(300.0, 300.0));
                });
        }
    }

    /// Draw the popups. `params` provide fonts and base text size;
    /// `key_held`: the lookup key is down (for looking up inside a popup).
    #[allow(clippy::too_many_arguments)]
    pub fn ui(
        &mut self,
        ctx: &egui::Context,
        params: &Params,
        show_freq: bool,
        key_held: bool,
        key: LookupKey,
        now: f64,
        reader_keys: Option<&crate::shortcuts::ReaderShortcuts>,
    ) {
        self.note_dwell(ctx, now);
        let popup_th = popup_theme_for(ctx, &self.theme, reader_keys.is_some());
        // Screen lookups use the app's fixed A/N bindings, even over reader panels.
        let keys = match reader_keys {
            Some(keys) if self.screen_origin().is_none() => PopupKeys::Reader(keys),
            _ => PopupKeys::App,
        };
        let look = Look::of(&popup_th).with_custom_tones(self.custom_tone_colors);
        self.renderer.set_look(&look);
        self.renderer.images.next_frame();
        self.renderer.images.poll(ctx);
        let screen = crate::palette::popup_bounds(ctx);
        let size = self
            .font_size
            .filter(|s| s.is_finite())
            .map(|s| s.clamp(10.0, 36.0))
            .unwrap_or_else(|| (params.base * 0.84).max(14.0));
        // The entries' area: as dragged, or the default; within the window.
        let want = self.size.unwrap_or(vec2(
            size * DEFAULT_CHARS - FRAME_H,
            size * 1.45 * DEFAULT_LINES,
        ));
        let width = (want.x + FRAME_H).clamp(280.0, (screen.width() - 24.0).max(240.0));
        let content_h = want.y.clamp(120.0, (screen.height() * 0.9).max(120.0));
        self.size_changed = false;
        // A click on a popup closes the popups opened from it (where the
        // popups were last frame, as egui finds what the pointer is on).
        if ctx.input(|i| i.pointer.primary_clicked())
            && let Some(p) = ctx.input(|i| i.pointer.interact_pos())
            && let Some(top) = self
                .levels
                .iter()
                .rposition(|l| l.rect.is_some_and(|r| r.contains(p)))
            && top + 1 < self.levels.len()
        {
            self.levels.truncate(top + 1);
            self.asked = None;
        }
        #[cfg(test)]
        let t = std::time::Instant::now();
        self.build_until = std::time::Instant::now() + BUILD_BUDGET;
        self.built = 0;
        self.typed_ids.clear();
        #[cfg(test)]
        self.typed_rects.clear();
        // The popup whose text the pointer is on, with the key held.
        let mut on_text = None;
        let mut level = 0;
        while level < self.levels.len() {
            let anchor = if level == 0 {
                self.anchor
            } else {
                self.levels[level].anchor
            };
            let Some(anchor) = anchor else {
                self.levels.truncate(level);
                break;
            };
            let w = width - (level as f32 * 24.0).min(width * 0.3);
            // A word looked up in this popup: its child popup replaces any
            // above it, and is drawn in this frame (the loop goes on to it).
            if let Some((text, origin, anchor)) = self.draw_level(
                ctx, level, anchor, w, content_h, size, params, show_freq, key_held, &popup_th,
                &look, keys,
            ) {
                let link = matches!(origin, Origin::Link(_));
                if !link {
                    on_text = Some(level);
                }
                if !self.asked_for(origin) && (link || self.rested(origin, key, now, ctx)) {
                    self.ask(text, origin, Some(anchor), None);
                }
            }
            level += 1;
        }
        // On a parent popup, off its text, with the key held: auto-hide's
        // count for the popups opened from it. On a child, the parents stay.
        if key_held
            && let Some(p) = ctx.pointer_hover_pos()
            && let Some(top) = self
                .levels
                .iter()
                .rposition(|l| l.rect.is_some_and(|r| r.contains(p)))
            && on_text != Some(top)
        {
            self.count_off(top + 1, now, ctx);
        }
        // A popup shows above every other, once, when it first shows: a
        // child above the parent it came from, even if the parent was raised
        // by a click (egui raises an area clicked; raising every frame would
        // keep that order). A click on a parent closes its children, so it
        // can't come back over them.
        // When the parent is raised in the same frame (a link clicked in it:
        // egui raises the area pressed or clicked), both want the top and
        // egui keeps their old order, which may have the child's layer below:
        // the child is then made the parent's sublayer, put right above it.
        let layer = |level| egui::LayerId::new(egui::Order::Foreground, popup_id(level));
        let pressed_on = ctx
            .input(|i| i.pointer.any_pressed() || i.pointer.any_click())
            .then(|| ctx.pointer_interact_pos().and_then(|p| ctx.layer_id_at(p)))
            .flatten();
        for (level, l) in self.levels.iter_mut().enumerate() {
            if !l.raised {
                ctx.move_to_top(layer(level));
                if level > 0 && pressed_on == Some(layer(level - 1)) {
                    ctx.set_sublayer(layer(level - 1), layer(level));
                }
                l.raised = true;
            }
        }
        #[cfg(test)]
        {
            self.last_layout_ms = t.elapsed().as_secs_f32() * 1e3;
        }
    }

    /// Draw popup `level` beside `anchor`; returns a lookup asked from it.
    #[allow(clippy::too_many_arguments)]
    fn draw_level(
        &mut self,
        ctx: &egui::Context,
        level: usize,
        anchor: Rect,
        width: f32,
        content_h: f32,
        size: f32,
        params: &Params,
        show_freq: bool,
        key_held: bool,
        popup_th: &Theme,
        look: &Look,
        keys: PopupKeys<'_>,
    ) -> Option<(String, Origin, Rect)> {
        let screen = crate::palette::popup_bounds(ctx);
        // A fixed height: its entries scroll inside.
        let side_by_side = level == 0 && params.vertical;
        let (pos, max_h, down, left_side) = if side_by_side {
            // Beside the vertical column so the rest of the column stays readable.
            let right_room = screen.right() - anchor.right();
            let left_room = anchor.left() - screen.left();
            let place_left = left_room >= width + 14.0 || left_room >= right_room;
            let x = if place_left {
                (anchor.left() - 8.0 - width).max(screen.left() + 8.0)
            } else {
                (anchor.right() + 8.0).min((screen.right() - width - 8.0).max(screen.left() + 8.0))
            };
            let max_h = content_h.min(screen.height() - 16.0 - FRAME_V).max(100.0);
            let y = anchor.top().clamp(
                screen.top() + 8.0,
                (screen.bottom() - max_h - FRAME_V - 8.0).max(screen.top() + 8.0),
            );
            (pos2(x, y), max_h, true, place_left)
        } else {
            let max_h = content_h;
            let below = screen.bottom() - anchor.bottom();
            let above = anchor.top() - screen.top();
            let x = anchor.left().clamp(
                screen.left() + 8.0,
                (screen.right() - width - 8.0).max(screen.left() + 8.0),
            );
            let down = below >= max_h + FRAME_V + 14.0 || below >= above;
            let room = if down { below } else { above };
            let max_h = max_h.min(room - 14.0 - FRAME_V).max(100.0);
            // Placed by its top-left corner always: its height is fixed, so its
            // top is known now above the word too; egui would place a
            // bottom-anchored area from last frame's size, a frame off.
            let pos = if down {
                pos2(x, anchor.bottom() + 6.0)
            } else {
                pos2(
                    x,
                    (anchor.top() - 6.0 - max_h - FRAME_V).max(screen.top() + 2.0),
                )
            };
            (pos, max_h, down, false)
        };
        let pivot = egui::Align2::LEFT_TOP;
        let inner_w = width - FRAME_H;
        // The entries leave the scroll bar room at their right: it floats
        // over them (as wide as `bar_width` when hovered).
        let bar = ctx.style_of(ctx.theme()).spacing.scroll;
        let content_w = inner_w - bar.bar_width - bar.bar_inner_margin;
        let body_w = (content_w - BODY_INDENT).max(120.0);
        let mut entry_params = params.clone();
        entry_params.base = size;
        entry_params.content_w = body_w;
        entry_params.page_h = 1.0e6;
        entry_params.line_spacing = 1.42;
        entry_params.paragraph_spacing = None;
        entry_params.vertical = false;
        // Sans-serif throughout, whatever family a dictionary names.
        entry_params.serif_default = false;
        entry_params.fonts.serif = entry_params.fonts.sans.clone();
        entry_params.text = look.ink;
        entry_params.link = theme::readable(look.link, look.base, 4.2);
        entry_params.rule = look.border;
        entry_params.page = look.base;
        entry_params.dark = look.dark;
        entry_params.popup = Some(super::layout::PopupColors {
            surface: look.surface0,
            border: look.border,
        });
        let hkey = (
            body_w.to_bits(),
            size.to_bits(),
            super::fonts::atlas_epoch(ctx),
        );
        if self.levels[level].heights_key != hkey {
            self.levels[level].heights.clear();
            self.levels[level].heights_key = hkey;
        }
        let result = self.levels[level].result.clone();
        // The word a child popup was opened for: (group, part, src, len).
        let child_hl = self.levels.get(level + 1).and_then(|c| match c.origin {
            Origin::Popup((l, g, p, src)) if l == level => Some((g, p, src, c.result.matched())),
            _ => None,
        });
        // ↑ ↓ scroll the topmost popup.
        let topmost = level + 1 == self.levels.len();
        let scroll = if topmost {
            std::mem::take(&mut self.scroll_lines)
        } else {
            0
        };
        let mut want = None;
        let mut card_click = None;
        let mut known_click = None;
        let mut forced_click = None;
        let known_states: Vec<KnownButton> = result
            .groups
            .iter()
            .map(|g| self.known_state(&book_word(&result, g), g.is_korean()))
            .collect();
        // A word written apart is no name: it has no name button.
        let forced_states: Vec<Option<bool>> = result
            .groups
            .iter()
            .map(|g| {
                g.is_whole()
                    .then(|| self.is_forced(&book_word(&result, g), g.is_korean()))
            })
            .collect();
        let infos: Vec<HeaderInfo> = result
            .groups
            .iter()
            .map(|g| self.header_info(g, &book_word(&result, g)))
            .collect();
        let dicts = &self.dicts;
        let cards = &self.cards;
        let mut toggle_bar = None;
        let mut toggle_details = None;
        let mut heights: Vec<((usize, usize), f32)> = Vec::new();
        // The pointer, if this popup is what it is on (not the page under an
        // entry scrolled out of view, nor a child popup over this one).
        let layer = egui::LayerId::new(egui::Order::Foreground, popup_id(level));
        let pointer = ctx
            .pointer_hover_pos()
            .filter(|p| ctx.layer_id_at(*p) == Some(layer));
        let mut resize: Option<Vec2> = None;
        let clicked = ctx.input(|i| i.pointer.primary_clicked());
        let ppp = ctx.pixels_per_point();
        let fresh = self.levels[level].fresh;
        #[cfg(test)]
        let mut scroll_y = 0.0;
        #[cfg(test)]
        let mut drawn = (Vec::new(), Rect::NOTHING);
        let renderer = &mut self.renderer;
        let build_until = self.build_until;
        let mut built = self.built;
        let mut deferred = false;
        let typed = &mut self.typed;
        let typed_ids = &mut self.typed_ids;
        #[cfg(test)]
        let typed_rects = &mut self.typed_rects;
        let lvl = &self.levels[level];
        let area = egui::Area::new(popup_id(level))
            .order(egui::Order::Foreground)
            .fade_in(false)
            .fixed_pos(pos)
            .pivot(pivot)
            .constrain_to(screen)
            .show(ctx, |ui| {
                *ui.visuals_mut() = look.visuals();
                super::fonts::fix_text(ui);
                let frame = egui::Frame::new()
                    .fill(look.base)
                    .stroke(egui::Stroke::new(1.0, look.border))
                    .corner_radius(12)
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 6],
                        blur: 24,
                        spread: 0,
                        color: Color32::from_black_alpha(if look.dark { 105 } else { 45 }),
                    })
                    .inner_margin(egui::Margin::symmetric(FRAME_PAD_X, FRAME_PAD_Y))
                    .show(ui, |ui| {
                        ui.set_width(inner_w);
                        if topmost && let Some(err) = &cards.browse_error {
                            ui.label(
                                RichText::new(format!("Anki browser: {err}"))
                                    .size(size * 0.82)
                                    .color(theme::readable(look.red, look.base, 4.2)),
                            );
                            ui.add_space(6.0);
                        }
                        // Above its word, a popup takes all the room there: its
                        // bottom stays by the word whatever its entries' height
                        // (egui places it from last frame's size).
                        let mut scroll_area = egui::ScrollArea::both()
                            .id_salt(("dict-scroll", level))
                            .max_height(max_h)
                            .min_scrolled_height(max_h)
                            .auto_shrink([false, false]);
                        if fresh {
                            scroll_area = scroll_area.scroll_offset(Vec2::ZERO);
                        }
                        let _shown = scroll_area.show(ui, |ui| {
                            #[cfg(test)]
                            {
                                scroll_y = (ui.clip_rect().top() - ui.cursor().top()).max(0.0);
                            }
                            ui.spacing_mut().item_spacing.y = 0.0;
                            // Headers (their Anki buttons) and rules too.
                            ui.set_max_width(content_w);
                            if scroll != 0 {
                                ui.scroll_with_delta(vec2(0.0, -(scroll as f32) * size * 3.0));
                            }
                            for (gi, g) in result.groups.iter().enumerate() {
                                if gi > 0 {
                                    ui.add_space(14.0);
                                    let (sep_rect, _) = ui
                                        .allocate_exact_size(vec2(content_w, 1.0), Sense::hover());
                                    if ui.is_rect_visible(sep_rect) {
                                        ui.painter().hline(
                                            sep_rect.x_range(),
                                            sep_rect.center().y,
                                            egui::Stroke::new(1.0, look.border),
                                        );
                                    }
                                    ui.add_space(12.0);
                                }
                                let card = cards.shown().then(|| {
                                    let korean = g.is_korean();
                                    if cards.cfg.ready(korean) {
                                        CardButton::Status(cards.status(g))
                                    } else {
                                        CardButton::Setup { korean }
                                    }
                                });
                                if let Some(CardButton::Status(Some(Status::Failed(error)))) = &card
                                {
                                    ui.label(
                                        RichText::new(format!("Could not add to Anki: {error}"))
                                            .size(size * 0.82)
                                            .color(theme::readable(look.red, look.base, 4.2)),
                                    );
                                    ui.add_space(6.0);
                                }
                                let h = header(
                                    ui,
                                    gi,
                                    g,
                                    dicts,
                                    size,
                                    show_freq,
                                    card,
                                    Some(known_states[gi]),
                                    forced_states[gi],
                                    (topmost && gi == 0).then_some(keys),
                                    &infos[gi],
                                    look,
                                );
                                let _button = h.card_rect;
                                if h.card.is_some() {
                                    card_click = h.card;
                                }
                                if h.known {
                                    known_click = Some((book_word(&result, g), g.is_korean()));
                                }
                                if h.forced {
                                    forced_click = Some((book_word(&result, g), g.is_korean()));
                                }
                                #[cfg(test)]
                                drawn.0.extend(_button);
                                ui.add_space(10.0);
                                if g.is_unlisted() {
                                    let word = book_word(&result, g);
                                    let id = egui::Id::unique(("popup-typed", level, &word));
                                    typed_ids.extend([id.with("reading"), id.with("definition")]);
                                    let _rects = typed_fields(
                                        ui,
                                        typed.entry(word).or_default(),
                                        id,
                                        content_w,
                                        size,
                                        look,
                                    );
                                    #[cfg(test)]
                                    typed_rects.extend(_rects);
                                }
                                let mut prev_open = false;
                                for (pi, p) in g.parts.iter().enumerate() {
                                    let Some(dict) = dicts.get(p.dict) else {
                                        continue;
                                    };
                                    if pi > 0 {
                                        ui.add_space(if prev_open { 10.0 } else { 5.0 });
                                    }
                                    // Open unless the dictionary is set to start
                                    // collapsed; a click on its bar toggles it.
                                    let open = !dict.collapsed != lvl.bars.contains(&(gi, pi));
                                    prev_open = open;
                                    let bar = dict_header_bar(
                                        ui,
                                        content_w,
                                        &dict.title,
                                        p.glossaries.len(),
                                        open,
                                        size,
                                        look,
                                    );
                                    if bar.clicked() {
                                        toggle_bar = Some((gi, pi));
                                    }
                                    if !open {
                                        continue;
                                    }
                                    ui.add_space(6.0);
                                    // Below or above the view: reuse the measured (or
                                    // estimated) height without laying out or hashing.
                                    let clip = ui.clip_rect();
                                    let top = ui.cursor().top();
                                    if top > clip.bottom() + max_h {
                                        let h = lvl.heights.get(&(gi, pi)).copied().unwrap_or_else(
                                            || estimate(&p.glossaries, body_w, size),
                                        );
                                        ui.allocate_exact_size(
                                            vec2(content_w, h.max(1.0)),
                                            Sense::hover(),
                                        );
                                        continue;
                                    }
                                    if let Some(&h) = lvl.heights.get(&(gi, pi))
                                        && top + h.max(1.0) < clip.top() - 2.0
                                    {
                                        ui.allocate_exact_size(
                                            vec2(content_w, h.max(1.0)),
                                            Sense::hover(),
                                        );
                                        continue;
                                    }
                                    let empty = HashSet::new();
                                    let opened = lvl.details.get(&(gi, pi)).unwrap_or(&empty);
                                    let build =
                                        built == 0 || std::time::Instant::now() < build_until;
                                    let builds = renderer.builds;
                                    let Some(e) = renderer.part_if(
                                        ui.ctx(),
                                        dict,
                                        &p.glossaries,
                                        opened,
                                        &entry_params,
                                        build,
                                    ) else {
                                        // Over this frame's budget: its room
                                        // for now, built in the next frame.
                                        let h = lvl.heights.get(&(gi, pi)).copied().unwrap_or_else(
                                            || estimate(&p.glossaries, body_w, size),
                                        );
                                        ui.allocate_exact_size(
                                            vec2(content_w, h.max(1.0)),
                                            Sense::hover(),
                                        );
                                        deferred = true;
                                        continue;
                                    };
                                    built += (renderer.builds - builds) as usize;
                                    if lvl.heights.get(&(gi, pi)) != Some(&e.height) {
                                        heights.push(((gi, pi), e.height));
                                    }
                                    let (row_rect, _) = ui.allocate_exact_size(
                                        vec2(content_w, e.height.max(1.0)),
                                        Sense::hover(),
                                    );
                                    if !ui.is_rect_visible(row_rect) {
                                        continue;
                                    }
                                    // Subtle vertical guide rail along the left of the open section.
                                    let rail = Rect::from_min_max(
                                        pos2(row_rect.left() + 2.0, row_rect.top() + 1.0),
                                        pos2(row_rect.left() + 4.0, row_rect.bottom() - 1.0),
                                    );
                                    if rail.is_positive() {
                                        ui.painter().rect_filled(rail, 1.0, look.divider);
                                    }
                                    let rect = Rect::from_min_max(
                                        pos2(row_rect.left() + BODY_INDENT, row_rect.top()),
                                        row_rect.max,
                                    );
                                    let painter = ui.painter_at(rect.expand(2.0));
                                    let off = rect.min.to_vec2();
                                    if let Some((hg, hp, src, n)) = child_hl
                                        && (hg, hp) == (gi, pi)
                                    {
                                        for r in e.layout.char_rects(0, src..src + n as u32) {
                                            painter.rect_filled(
                                                r.translate(off),
                                                3.0,
                                                look.child_mark(),
                                            );
                                        }
                                    }
                                    for item in &e.layout.items {
                                        super::paint_item(
                                            &mut renderer.images,
                                            popup_th,
                                            &painter,
                                            item,
                                            off,
                                            ppp,
                                        );
                                    }
                                    // Links: toggles and cross-references.
                                    if let Some(p) = pointer.filter(|p| rect.contains(*p)) {
                                        let flow = p - off;
                                        let link =
                                            e.layout.links.iter().find(|l| l.rect.contains(flow));
                                        if let Some(l) = link {
                                            ui.ctx()
                                                .set_cursor_icon(egui::CursorIcon::PointingHand);
                                            if clicked {
                                                match e.chapter.links.get(l.target as usize) {
                                                    Some(LinkTarget::Toggle(n)) => {
                                                        toggle_details = Some((gi, pi, *n))
                                                    }
                                                    Some(LinkTarget::Lookup(word)) => {
                                                        want = Some((
                                                            word.clone(),
                                                            Origin::Link(level),
                                                            l.rect.translate(off),
                                                        ))
                                                    }
                                                    _ => {}
                                                }
                                            }
                                        }
                                        // Text is scanned, a link's too (a
                                        // click on one follows it instead).
                                        if want.is_none()
                                            && key_held
                                            && level + 1 < MAX_LEVELS
                                            && let Some(src) = e.layout.char_at(0, flow)
                                        {
                                            let text =
                                                scan_text(&e.chapter.chars, src as usize, 16);
                                            if !text.is_empty() {
                                                let r = e
                                                    .layout
                                                    .char_rects(0, src..src + 1)
                                                    .first()
                                                    .map_or(rect, |r| r.translate(off));
                                                want = Some((
                                                    text,
                                                    Origin::Popup((level, gi, pi, src)),
                                                    r,
                                                ));
                                            }
                                        }
                                    }
                                }
                            }
                        });
                        #[cfg(test)]
                        {
                            drawn.1 = _shown.inner_rect;
                        }
                    });
                // The grip in the corner away from the word: dragging it
                // resizes every popup (down and right, up and right, or down
                // and left when placed left of a vertical column).
                resize = resize_grip(
                    ui,
                    frame.response.rect,
                    left_side,
                    down,
                    look.surface2,
                    look.subtle,
                );
            });
        self.built = built;
        if deferred {
            ctx.request_repaint();
        }
        if let Some(d) = resize {
            let cur = vec2(inner_w + (level as f32 * 24.0).min(width * 0.3), max_h);
            let screen = crate::palette::popup_bounds(ctx);
            self.size = Some(vec2(
                (cur.x + d.x).clamp(216.0, (screen.width() - 48.0).max(216.0)),
                (cur.y + d.y).clamp(100.0, (screen.height() * 0.9).max(100.0)),
            ));
            self.size_changed = true;
        }
        match card_click {
            Some(CardClick::Add(group)) => {
                let spot = match self.levels[level].origin {
                    Origin::Page(s) => Some(s),
                    _ => None,
                };
                let typed = result
                    .groups
                    .get(group)
                    .filter(|g| g.is_unlisted())
                    .and_then(|g| self.typed.get(&book_word(&result, g)).cloned());
                self.cards.add(Source {
                    lookup: result.clone(),
                    group,
                    sentence: self.levels[level].sentence.clone(),
                    spot,
                    typed,
                });
            }
            Some(CardClick::Browse(id)) => self.cards.browse(id),
            Some(CardClick::Setup(korean)) => self.cards.open_setup_for(korean),
            None => {}
        }
        if let Some((w, korean)) = known_click.filter(|(w, _)| !w.is_empty()) {
            self.toggle_known(w, korean);
        }
        if let Some((w, korean)) = forced_click.filter(|(w, _)| !w.is_empty()) {
            self.toggle_forced(w, korean);
        }
        let l = &mut self.levels[level];
        l.fresh = false;
        #[cfg(test)]
        {
            l.scroll_y = scroll_y;
            l.drawn = drawn;
        }
        l.rect = Some(area.response.rect);
        l.heights.extend(heights);
        if let Some(b) = toggle_bar
            && !l.bars.remove(&b)
        {
            l.bars.insert(b);
        }
        if let Some((g, p, n)) = toggle_details {
            l.heights.remove(&(g, p));
            let s = l.details.entry((g, p)).or_default();
            if !s.remove(&n) {
                s.insert(n);
            }
        }
        want
    }
}

/// Draw the grip on the corner away from the anchor and return the size change.
pub(super) fn resize_grip(
    ui: &mut egui::Ui,
    rect: Rect,
    left: bool,
    down: bool,
    idle: Color32,
    hovered: Color32,
) -> Option<Vec2> {
    let corner = pos2(
        if left { rect.left() } else { rect.right() },
        if down { rect.bottom() } else { rect.top() },
    );
    let dx = if left { 1.0 } else { -1.0 };
    let dy = if down { -1.0 } else { 1.0 };
    let grip = Rect::from_two_pos(corner, corner + vec2(dx * (GRIP + 2.0), dy * (GRIP + 2.0)));
    let response = ui
        .interact(grip, ui.scope_id().with("resize-grip"), Sense::drag())
        .on_hover_cursor(if left == down {
            egui::CursorIcon::ResizeNeSw
        } else {
            egui::CursorIcon::ResizeNwSe
        });
    let color = if response.hovered() || response.dragged() {
        hovered
    } else {
        idle
    };
    let tip = corner + vec2(dx * 4.0, dy * 4.0);
    for k in 1..=2 {
        let offset = k as f32 * 4.0;
        ui.painter().line_segment(
            [tip + vec2(dx * offset, 0.0), tip + vec2(0.0, dy * offset)],
            egui::Stroke::new(1.25, color),
        );
    }
    response.dragged().then(|| {
        let d = response.drag_delta();
        vec2(-d.x * dx, -d.y * dy)
    })
}

/// Full-width collapsible header bar for one dictionary section.
fn dict_header_bar(
    ui: &mut egui::Ui,
    width: f32,
    title: &str,
    gloss_count: usize,
    open: bool,
    size: f32,
    look: &Look,
) -> egui::Response {
    let pad = vec2(9.0, 5.0);
    let title_size = (size * 0.80).max(11.5);
    let caret_size = (size * 0.70).max(10.5);
    let font = egui::FontId::new(title_size, super::fonts::fixed(ui.ctx()));
    let count_font = egui::FontId::new((size * 0.74).max(10.5), super::fonts::fixed(ui.ctx()));
    let count_text = (gloss_count > 1).then(|| format!("×{gloss_count}"));
    let count_galley =
        count_text.map(|t| ui.fonts_mut(|f| f.layout_no_wrap(t, count_font, look.faint)));
    let count_w = count_galley.as_ref().map_or(0.0, |g| g.size().x + 8.0);
    let caret_slot = caret_size + 7.0;
    let title_max = (width - 2.0 * pad.x - caret_slot - count_w).max(40.0);
    let title_color = theme::readable(look.subtle, look.section, 4.2);
    let title_galley = ui.fonts_mut(|f| f.layout(title.to_owned(), font, title_color, title_max));
    let h = title_galley.size().y.max(caret_size) + 2.0 * pad.y;
    let (rect, resp) = ui.allocate_exact_size(vec2(width, h), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let bg = if resp.hovered() {
            look.section_hover
        } else {
            look.section
        };
        p.rect_filled(rect, 6.0, bg);
        let caret = if open {
            super::icons::CARET_DOWN
        } else {
            super::icons::CARET_RIGHT
        };
        let caret_color = if resp.hovered() {
            title_color
        } else {
            look.faint
        };
        super::icons::paint(
            p,
            pos2(rect.left() + pad.x + caret_size * 0.45, rect.center().y),
            caret,
            caret_size,
            false,
            caret_color,
        );
        let title_y = rect.center().y - title_galley.size().y * 0.5;
        p.galley(
            pos2(rect.left() + pad.x + caret_slot, title_y),
            title_galley,
            title_color,
        );
        if let Some(cg) = count_galley {
            let cy = rect.center().y - cg.size().y * 0.5;
            p.galley(pos2(rect.right() - pad.x - cg.size().x, cy), cg, look.faint);
        }
    }
    resp
}

pub(super) fn popup_id(level: usize) -> egui::Id {
    egui::Id::unique(("reader-dict-popup", level))
}

/// Whether `layer` is one of the dictionary popup areas.
pub(super) fn is_popup_layer(layer: egui::LayerId) -> bool {
    layer.order == egui::Order::Foreground
        && (0..MAX_LEVELS).any(|level| layer.id == popup_id(level))
}

/// A height for glossaries not laid out yet: their text at about a third of
/// the JSON's bytes, in lines of the popup's width.
fn estimate(gl: &[hanstat::dict::lookup::Gloss], width: f32, size: f32) -> f32 {
    let bytes: usize = gl
        .iter()
        .map(|g| g.json.as_ref().map_or(20, |j| j.len()))
        .sum();
    let chars = bytes as f32 / 3.0;
    let per_line = (width / size).max(4.0);
    (chars / per_line).ceil().max(1.0) * size * 1.45 + gl.len() as f32 * size * 0.6
}

/// The entry of a word no dictionary has: a line saying so, and boxes for
/// its reading and definition (for its Anki card; either may stay empty).
/// Returns where the boxes are.
fn typed_fields(
    ui: &mut egui::Ui,
    t: &mut Typed,
    id: egui::Id,
    width: f32,
    size: f32,
    look: &Look,
) -> [Rect; 2] {
    let quiet = theme::readable(look.subtle, look.base, 4.2);
    let small = size * 0.82;
    ui.label(
        RichText::new("Not in your dictionaries. You can add a reading and definition to the Anki note. Both are optional.")
            .size(small)
            .color(quiet),
    );
    let field = |ui: &mut egui::Ui, name: &str, text: &mut String, rows: usize| {
        ui.add_space(10.0);
        let label = ui.label(RichText::new(name).size(small).color(quiet));
        ui.add_space(4.0);
        let edit = if rows > 1 {
            egui::TextEdit::multiline(text).desired_rows(rows)
        } else {
            egui::TextEdit::singleline(text)
        };
        ui.add(
            edit.id(id.with(name.to_ascii_lowercase()))
                .hint_text(RichText::new("Optional").size(size).color(look.faint))
                .font(egui::FontId::proportional(size))
                .text_color(look.text)
                .desired_width(width)
                .margin(vec2(8.0, 5.0)),
        )
        .labelled_by(label.id)
        .rect
    };
    [
        field(ui, "Reading", &mut t.reading, 1),
        field(ui, "Definition", &mut t.definition, 3),
    ]
}

/// What a click on an entry's header buttons asks for.
struct HeaderClicks {
    card: Option<CardClick>,
    known: bool,
    forced: bool,
    /// Where the Anki button was drawn (tests).
    card_rect: Option<Rect>,
}

#[derive(Clone, Copy)]
enum PopupKeys<'a> {
    App,
    Reader(&'a crate::shortcuts::ReaderShortcuts),
}

/// What a group's header says besides the dictionaries.
#[derive(Default)]
struct HeaderInfo {
    /// Its levels in the lists in use: (list, level) as the pill shows them,
    /// and the list's full name.
    levels: Vec<(&'static str, String, &'static str)>,
    /// How often the books use it ([`super::word_info::counts_line`]).
    counts: Option<String>,
    /// Looked up more than once.
    looked_up: Option<crate::reading_stats::LookedUp>,
    /// The reading's syllables and tones, to colour.
    tones: Option<Vec<(std::ops::Range<usize>, u8)>>,
    /// Colour the reading, and the headword's characters, by [`Self::tones`].
    reading_tones: bool,
    word_tones: bool,
}

/// How long a page lookup is shown before it counts as looked up (s).
const DWELL: f64 = 1.0;

/// `word`'s Han characters in their syllables' tone colours, in order (the
/// neutral tone, and anything not Han, in the headword's own colour).
fn word_job(
    font: egui::FontId,
    word: &str,
    tones: &[(std::ops::Range<usize>, u8)],
    look: &Look,
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let mut syllables = tones.iter().map(|t| t.1);
    let mut buf = [0u8; 4];
    for c in word.chars() {
        let color = if hanstat::chars::is_han(c) {
            match syllables.next() {
                Some(t @ 1..=4) => look.tones[t as usize - 1],
                _ => look.text,
            }
        } else {
            look.text
        };
        let mut f = egui::TextFormat::simple(font.clone(), color);
        f.valign = egui::Align::Center;
        job.append(c.encode_utf8(&mut buf), 0.0, f);
    }
    job
}

/// `reading` with each syllable in its tone's colour ([`Look::tones`]; the
/// neutral tone and what lies between syllables in `plain`).
fn tone_job(
    font: egui::FontId,
    reading: &str,
    tones: &[(std::ops::Range<usize>, u8)],
    plain: Color32,
    look: &Look,
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let mut at = 0;
    let add = |job: &mut egui::text::LayoutJob, text: &str, color| {
        if !text.is_empty() {
            // Centred, as a plain label is (egui's text_valign).
            let mut f = egui::TextFormat::simple(font.clone(), color);
            f.valign = egui::Align::Center;
            job.append(text, 0.0, f);
        }
    };
    for (r, t) in tones {
        add(&mut job, &reading[at..r.start], plain);
        let color = match t {
            1..=4 => look.tones[*t as usize - 1],
            _ => plain,
        };
        add(&mut job, &reading[r.clone()], color);
        at = r.end;
    }
    add(&mut job, &reading[at..], plain);
    job
}

impl Popup {
    /// A page lookup shown [`DWELL`] seconds counts as looked up: its first
    /// entry's word goes to [`Self::looked_up`] (passing over words on the
    /// way to another doesn't count).
    fn note_dwell(&mut self, ctx: &egui::Context, now: f64) {
        let Some(l) = self
            .levels
            .first()
            .filter(|l| matches!(l.origin, Origin::Page(_)))
        else {
            self.dwell = None;
            return;
        };
        let Some(g) = l.result.groups.first() else {
            self.dwell = None;
            return;
        };
        let id = Arc::as_ptr(&l.result) as usize as u64;
        match self.dwell {
            Some((i, _, true)) if i == id => {}
            Some((i, since, false)) if i == id => {
                if now - since >= DWELL {
                    let w = book_word(&l.result, g);
                    self.looked_up.push((w, g.is_korean()));
                    self.dwell = Some((id, since, true));
                } else {
                    ctx.request_repaint_after(Duration::from_secs_f64(DWELL - (now - since)));
                }
            }
            _ => {
                self.dwell = Some((id, now, false));
                ctx.request_repaint_after(Duration::from_secs_f64(DWELL));
            }
        }
    }

    /// The words looked up on the page since last asked.
    pub fn take_looked_up(&mut self) -> Vec<(String, bool)> {
        std::mem::take(&mut self.looked_up)
    }

    fn header_info(&self, g: &hanstat::dict::lookup::Group, book_word: &str) -> HeaderInfo {
        let head = g.headword.as_str();
        let korean = g.is_korean();
        let levels = if korean {
            hanstat::korean::curriculum_level(head)
                .map(|n| {
                    (
                        "NIKL",
                        n.to_string(),
                        "National Institute of Korean Language curriculum",
                    )
                })
                .into_iter()
                .collect()
        } else {
            self.level_lists
                .iter()
                .filter_map(|l| {
                    l.level(head).map(|n| {
                        let (list, level) = l.parts(n);
                        (list, level, l.name())
                    })
                })
                .collect()
        };
        let count =
            |c: &Option<Arc<super::word_info::WordCounts>>| c.as_ref().and_then(|c| c.get(head));
        let counts = (self.show_counts && self.counts_korean == korean)
            .then(|| {
                super::word_info::counts_line(
                    count(&self.book_counts).map(|c| c.0),
                    count(&self.lib_counts),
                )
            })
            .flatten();
        let looked_up = (self.show_lookups && !book_word.is_empty())
            .then(|| crate::reading_stats::lookup_of(book_word, korean))
            .flatten()
            .filter(|l| l.count >= 2);
        let tones = (!korean
            && (self.tone_colors || self.tone_colors_word)
            && !g.reading.is_empty()
            && g.reading != g.headword)
            .then(|| {
                let n = head.chars().filter(|&c| hanstat::chars::is_han(c)).count();
                super::pinyin::tones(&g.reading, n)
            })
            .flatten();
        HeaderInfo {
            levels,
            counts,
            looked_up,
            tones,
            reading_tones: self.tone_colors,
            word_tones: self.tone_colors_word,
        }
    }
}

/// A group's headword, reading, frequency ranks, and its name / known /
/// Anki action buttons at the right.
#[allow(clippy::too_many_arguments)]
fn header(
    ui: &mut egui::Ui,
    gi: usize,
    g: &hanstat::dict::lookup::Group,
    dicts: &[DictInfo],
    size: f32,
    show_freq: bool,
    card: Option<CardButton>,
    known: Option<KnownButton>,
    forced: Option<bool>,
    shortcut: Option<PopupKeys<'_>>,
    info: &HeaderInfo,
    look: &Look,
) -> HeaderClicks {
    let top = ui.cursor().min;
    let full = ui.available_width();
    let side = (size * 1.72).round().clamp(26.0, 34.0);
    let gap = 7.0;
    let buttons =
        known.is_some() as u8 as f32 + card.is_some() as u8 as f32 + forced.is_some() as u8 as f32;
    let reserve = (buttons * side + (buttons - 1.0).max(0.0) * gap + 10.0).max(0.0);
    let row = ui.allocate_ui_with_layout(
        vec2((full - reserve).max(1.0), side),
        egui::Layout::left_to_right(egui::Align::Max).with_main_wrap(true),
        |ui| {
            ui.spacing_mut().item_spacing = vec2(10.0, 2.0);
            match info.tones.as_ref().filter(|_| info.word_tones) {
                Some(tones) => {
                    let font = crate::palette::bold(size * 1.68);
                    ui.label(word_job(font, &g.headword, tones, look));
                }
                None => {
                    ui.label(crate::palette::bold_text(&g.headword, size * 1.68).color(look.text));
                }
            }
            if g.reading != g.headword && !g.reading.is_empty() {
                let plain = theme::readable(look.subtle, look.base, 4.2);
                match info.tones.as_ref().filter(|_| info.reading_tones) {
                    Some(tones) => {
                        let font = egui::FontId::new(
                            size * 1.06,
                            egui::TextStyle::Body.resolve(ui.style()).family,
                        );
                        ui.label(tone_job(font, &g.reading, tones, plain, look));
                    }
                    None => {
                        ui.add(egui::Label::new(
                            RichText::new(&g.reading).size(size * 1.06).color(plain),
                        ));
                    }
                }
            }
            // Korean: the standard pronunciation, from the pronunciation
            // dictionaries.
            if !g.pron.is_empty() {
                let plain = theme::readable(look.subtle, look.base, 4.2);
                ui.label(
                    RichText::new(g.pron.join(" "))
                        .size(size * 1.06)
                        .color(plain),
                )
                .on_hover_text("Standard pronunciation");
            }
        },
    );
    // Beside the headword, on the first line: name, ✓, then +.
    let line = row.response.rect.height().min(size * 1.68 * 1.45);
    let y = top.y + ((line - side) / 2.0).max(0.0);
    let card_rect = Rect::from_min_size(pos2(top.x + full - side, y), vec2(side, side));
    let known_x = if card.is_some() {
        card_rect.left() - gap - side
    } else {
        card_rect.left()
    };
    let known_rect = Rect::from_min_size(pos2(known_x, y), vec2(side, side));
    let forced_rect = known_rect.translate(vec2(-(gap + side), 0.0));
    let forced_clicked =
        forced.is_some_and(|on| forced_button(ui, forced_rect, gi, on, shortcut, look));
    let known_clicked = known.is_some_and(|k| known_button(ui, known_rect, gi, k, shortcut, look));
    let (card_click, card_drawn) = match card {
        Some(card) => (card_button(ui, card_rect, gi, card, look), Some(card_rect)),
        None => (None, None),
    };
    // The headword's other forms its dictionaries named (與 under 与).
    if !g.forms.is_empty() {
        ui.add_space(2.0);
        let plain = theme::readable(look.subtle, look.base, 4.2);
        ui.add(
            egui::Label::new(
                RichText::new(g.forms.join(" · "))
                    .size(size * 1.25)
                    .color(plain),
            )
            .wrap(),
        )
        .on_hover_text("The headword's other forms, as its dictionaries give them");
    }
    if !info.levels.is_empty()
        || info.counts.is_some()
        || info.looked_up.is_some()
        || !g.trace.is_empty()
    {
        ui.add_space(7.0);
        ui.allocate_ui_with_layout(
            vec2(full, 1.0),
            egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true),
            |ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 5.0);
                for (list, level, name) in &info.levels {
                    pill(ui, list, level, false, size, look.link, look).on_hover_text(*name);
                }
                let small = (size * FREQ_FONT_SCALE).max(11.0);
                let subtle = theme::readable(look.subtle, look.base, 4.2);
                if !g.trace.is_empty() {
                    ui.label(
                        RichText::new(trace_line(&g.headword, &g.trace))
                            .size(small)
                            .color(subtle),
                    )
                    .on_hover_text("How the word in the book is made from this entry");
                }
                if let Some(c) = &info.counts {
                    ui.label(RichText::new(c).size(small).color(subtle))
                        .on_hover_text("As the Library's word counts have it");
                }
                if let Some(l) = &info.looked_up {
                    let flagged = l.count >= 3 && matches!(known, Some(KnownButton::Unknown));
                    let color = if flagged {
                        theme::readable(look.orange, look.base, 4.2)
                    } else {
                        subtle
                    };
                    ui.label(
                        RichText::new(format!("Looked up {}×", l.count))
                            .size(small)
                            .color(color),
                    )
                    .on_hover_text(format!(
                        "First looked up on {}, last on {}. Each popup shown for a second counts.",
                        crate::reading_stats::date_of(l.first),
                        crate::reading_stats::date_of(l.last)
                    ));
                }
            },
        );
    }
    if show_freq && !g.freqs.is_empty() {
        ui.add_space(7.0);
        ui.allocate_ui_with_layout(
            vec2(full, 1.0),
            egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true),
            |ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 5.0);
                for b in &g.freqs {
                    let v = b
                        .values
                        .iter()
                        .map(|v| v.display.as_str())
                        .collect::<Vec<_>>()
                        .join(", ");
                    let name = dicts.get(b.dict).map_or("", |d| d.title.as_str());
                    freq_badge_parts(ui, name, &v, b.folded, size, look).on_hover_text(
                        if b.folded {
                            "The rank of the Simplified form: this list has none for the Traditional one"
                        } else {
                            "Frequency rank"
                        },
                    );
                }
            },
        );
    }
    HeaderClicks {
        card: card_click,
        known: known_clicked,
        forced: forced_clicked,
        card_rect: card_drawn,
    }
}

/// A Korean entry's endings as the word was built, innermost first:
/// "먹다 + -았/었- + -아/어요" (the trace lists them outermost first).
fn trace_line(headword: &str, trace: &[&str]) -> String {
    let mut s = headword.to_owned();
    for t in trace.iter().rev() {
        s.push_str(" + ");
        s.push_str(t);
    }
    s
}

/// The fill, border and icon colours of a square header button: tinted with
/// `accent` when on, plain surface when off.
fn button_colors(
    look: &Look,
    accent: Option<Color32>,
    hovered: bool,
) -> (Color32, Color32, Color32) {
    let dark = look.dark;
    match accent {
        Some(c) => {
            let fill_a = if hovered {
                if dark { 0.25 } else { 0.20 }
            } else if dark {
                0.16
            } else {
                0.12
            };
            let bg = theme::mix(c, look.base, fill_a);
            let bd = theme::mix(c, look.base, if dark { 0.36 } else { 0.30 });
            (bg, bd, theme::readable(c, bg, 4.0))
        }
        None => {
            let bg = if hovered {
                look.surface1
            } else {
                look.surface0
            };
            let fg = if hovered {
                look.text
            } else {
                theme::readable(look.subtle, bg, 4.0)
            };
            (bg, look.border, fg)
        }
    }
}

/// An entry's name button: outlined while the word isn't forced (a click
/// forces it as one word, a name, in every book), filled in the theme's
/// orange once forced (a click stops forcing it).
fn forced_button(
    ui: &mut egui::Ui,
    rect: Rect,
    gi: usize,
    on: bool,
    shortcut: Option<PopupKeys<'_>>,
    look: &Look,
) -> bool {
    let (tip, name) = if on {
        (
            "One of your names: always one word, left out of the difficulty. Click to remove it",
            "Name",
        )
    } else {
        (
            "Add as a name: always counted as one word and left out of the difficulty, in every book",
            "Add as name",
        )
    };
    let resp = ui.interact(
        rect,
        ui.scope_id().with(("forced-word", gi)),
        Sense::click(),
    );
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    let hovered = resp.hovered();
    let (bg, stroke, fg) = button_colors(look, on.then_some(look.orange), hovered);
    let p = ui.painter();
    p.rect_filled(rect, 7.0, bg);
    p.rect_stroke(
        rect,
        7.0,
        egui::Stroke::new(1.0, stroke),
        egui::StrokeKind::Inside,
    );
    super::icons::paint(
        p,
        rect.center(),
        super::icons::USER,
        rect.height() * 0.6,
        on,
        fg,
    );
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let clicked = resp.clicked();
    resp.on_hover_text(match shortcut {
        Some(PopupKeys::Reader(keys)) => {
            keys.hint(ui.ctx(), crate::shortcuts::ReaderAction::ForceName, tip)
        }
        Some(PopupKeys::App) => format!("{tip} (N)"),
        None => tip.to_owned(),
    });
    clicked
}

/// An entry's ✓ button: outlined while the word isn't known (a click marks
/// it), filled in the theme's green/teal once marked (a click unmarks it),
/// filled in the link colour when Anki or a word list knows it (a click marks
/// a word list's word not known; Anki's isn't clickable).
fn known_button(
    ui: &mut egui::Ui,
    rect: Rect,
    gi: usize,
    state: KnownButton,
    shortcut: Option<PopupKeys<'_>>,
    look: &Look,
) -> bool {
    let enabled = state.clickable();
    let (accent, filled, tip, name) = match state {
        KnownButton::Unknown => (None, false, "Mark as known".to_owned(), "Mark known"),
        KnownButton::Marked => (
            Some(look.green),
            true,
            "Marked known by you. Click to unmark it".to_owned(),
            "Known",
        ),
        KnownButton::From(s) => (
            Some(look.link),
            true,
            if enabled {
                format!("Known: {}. Click to mark it as unknown", from_label(s))
            } else {
                format!("Known: {}", from_label(s))
            },
            "Known",
        ),
    };
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let resp = ui.interact(rect, ui.scope_id().with(("known-word", gi)), sense);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, name));
    let hovered = resp.hovered() && enabled;
    let (bg, stroke, fg) = button_colors(look, accent, hovered);
    let p = ui.painter();
    p.rect_filled(rect, 7.0, bg);
    p.rect_stroke(
        rect,
        7.0,
        egui::Stroke::new(1.0, stroke),
        egui::StrokeKind::Inside,
    );
    // Phosphor's check circle: outlined, or filled once known.
    super::icons::paint(
        p,
        rect.center(),
        super::icons::CHECK_CIRCLE,
        rect.height() * 0.64,
        filled,
        fg,
    );
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let clicked = resp.clicked();
    resp.on_hover_text(match shortcut.filter(|_| enabled) {
        Some(PopupKeys::Reader(keys)) => {
            keys.hint(ui.ctx(), crate::shortcuts::ReaderAction::MarkKnown, &tip)
        }
        Some(PopupKeys::App) => format!("{tip} (A)"),
        None => tip,
    });
    clicked
}

fn from_label(s: KnownStatus) -> &'static str {
    match s {
        KnownStatus::Mature => "mature in Anki",
        KnownStatus::Young => "young in Anki",
        _ => "in a word list (HSK, TOCFL, a list or a book marked read)",
    }
}

/// An entry's Anki button: + to add (muted when the word is already in Anki),
/// ✔ once added (opens it in Anki's browser).
fn card_button(
    ui: &mut egui::Ui,
    rect: Rect,
    gi: usize,
    card: CardButton,
    look: &Look,
) -> Option<CardClick> {
    enum Glyph {
        Plus,
        Check,
        Ellipsis,
    }
    let dark = look.dark;
    let (glyph, tint, enabled, tip, click): (
        Glyph,
        Option<Color32>,
        bool,
        String,
        Option<CardClick>,
    ) = match card {
        CardButton::Setup { korean } => (
            Glyph::Plus,
            None,
            true,
            if korean {
                "Add to Anki: choose a deck, note type and fields for Korean words first"
            } else {
                "Add to Anki: choose a deck, note type and fields first"
            }
            .into(),
            Some(CardClick::Setup(korean)),
        ),
        CardButton::Status(None | Some(Status::Checking)) => (
            Glyph::Plus,
            None,
            true,
            "Add to Anki".into(),
            Some(CardClick::Add(gi)),
        ),
        CardButton::Status(Some(Status::CanAdd)) => (
            Glyph::Plus,
            Some(look.teal),
            true,
            "Add to Anki".into(),
            Some(CardClick::Add(gi)),
        ),
        CardButton::Status(Some(Status::Duplicate)) => {
            (Glyph::Plus, None, false, "Already in Anki".into(), None)
        }
        CardButton::Status(Some(Status::Adding)) => {
            (Glyph::Ellipsis, None, false, "Adding…".into(), None)
        }
        CardButton::Status(Some(Status::Added(id))) => (
            Glyph::Check,
            Some(look.green),
            true,
            "Added. Click to see it in Anki's browser".into(),
            Some(CardClick::Browse(*id)),
        ),
        CardButton::Status(Some(Status::AddedWithout(id, why))) => (
            Glyph::Check,
            Some(look.yellow),
            true,
            format!("Added, without audio: {why}\nClick to see it in Anki's browser"),
            Some(CardClick::Browse(*id)),
        ),
        CardButton::Status(Some(Status::Failed(e))) => (
            Glyph::Plus,
            Some(look.red),
            true,
            format!("{e}\nClick to try adding it anyway"),
            Some(CardClick::Add(gi)),
        ),
    };
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let resp = ui.interact(rect, ui.scope_id().with(("anki-card", gi)), sense);
    let hovered = resp.hovered() && enabled;
    let (bg, stroke, fg) = if !enabled {
        (look.mantle, look.divider, look.surface2)
    } else if let Some(c) = tint {
        let fill_a = if hovered {
            if dark { 0.25 } else { 0.20 }
        } else if dark {
            0.15
        } else {
            0.11
        };
        let bg = theme::mix(c, look.base, fill_a);
        let bd = theme::mix(c, look.base, if dark { 0.36 } else { 0.30 });
        (bg, bd, theme::readable(c, bg, 4.0))
    } else {
        let bg = if hovered {
            look.surface1
        } else {
            look.surface0
        };
        let fg = if hovered {
            look.text
        } else {
            theme::readable(look.subtle, bg, 4.0)
        };
        (bg, look.border, fg)
    };
    let p = ui.painter();
    p.rect_filled(rect, 7.0, bg);
    p.rect_stroke(
        rect,
        7.0,
        egui::Stroke::new(1.0, stroke),
        egui::StrokeKind::Inside,
    );
    match glyph {
        Glyph::Plus => {
            let c = rect.center();
            let arm = (rect.height() * 0.21).round().max(4.0);
            let s = egui::Stroke::new(1.8, fg);
            p.line_segment([pos2(c.x - arm, c.y), pos2(c.x + arm, c.y)], s);
            p.line_segment([pos2(c.x, c.y - arm), pos2(c.x, c.y + arm)], s);
        }
        Glyph::Check => {
            super::icons::paint(
                p,
                rect.center(),
                super::icons::CHECK,
                rect.height() * 0.62,
                true,
                fg,
            );
        }
        Glyph::Ellipsis => {
            let font = egui::FontId::new(rect.height() * 0.62, super::fonts::fixed(ui.ctx()));
            p.text(rect.center(), egui::Align2::CENTER_CENTER, "…", font, fg);
        }
    }
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let clicked = resp.clicked();
    resp.on_hover_text(tip);
    if clicked { click } else { None }
}

const FREQ_FONT_SCALE: f32 = 0.76;
const FREQ_PAD_X: f32 = 8.0;
const FREQ_PAD_Y: f32 = 3.0;

/// One frequency rank pill with muted list name and highlighted rank number.
/// Laid out whole before placement so a badge wraps cleanly to the next line
/// rather than splitting mid-pill.
fn freq_badge_parts(
    ui: &mut egui::Ui,
    name: &str,
    rank: &str,
    folded: bool,
    size: f32,
    look: &Look,
) -> egui::Response {
    pill(ui, name, rank, folded, size, look.teal, look)
}

/// A rounded pill: `name` in the secondary text, `rank` bold, tinted with
/// `hue` (frequency ranks: teal; levels: the accent).
fn pill(
    ui: &mut egui::Ui,
    name: &str,
    rank: &str,
    folded: bool,
    size: f32,
    hue: Color32,
    look: &Look,
) -> egui::Response {
    let pad = vec2(FREQ_PAD_X, FREQ_PAD_Y);
    let line = (ui.max_rect().width() - 2.0 * pad.x).max(size);
    let dark = look.dark;
    let bg = theme::mix(hue, look.base, if dark { 0.11 } else { 0.085 });
    let bd = theme::mix(hue, look.base, if dark { 0.24 } else { 0.20 });
    let name_fg = theme::readable(look.subtle, bg, 4.2);
    let rank_fg = theme::readable(hue, bg, 4.4);
    let font_size = (size * FREQ_FONT_SCALE).max(11.0);
    let regular = egui::FontId::new(font_size, super::fonts::fixed(ui.ctx()));
    let bold = crate::palette::bold(font_size);
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = line;
    if !name.is_empty() {
        job.append(
            name,
            0.0,
            egui::TextFormat::simple(regular.clone(), name_fg),
        );
        if !rank.is_empty() {
            job.append(" ", 0.0, egui::TextFormat::simple(regular.clone(), name_fg));
        }
    }
    if !rank.is_empty() {
        job.append(rank, 0.0, egui::TextFormat::simple(bold, rank_fg));
    }
    if folded {
        job.append(
            " 简",
            0.0,
            egui::TextFormat::simple(regular, theme::readable(look.faint, bg, 3.2)),
        );
    }
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let (rect, resp) = ui.allocate_exact_size(galley.size() + 2.0 * pad, Sense::hover());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        p.rect_filled(rect, 6.0, bg);
        p.rect_stroke(
            rect,
            6.0,
            egui::Stroke::new(1.0, bd),
            egui::StrokeKind::Inside,
        );
        p.galley(rect.min + pad, galley, rank_fg);
    }
    resp
}

#[cfg(test)]
fn freq_badge(ui: &mut egui::Ui, text: String, size: f32, look: &Look) -> egui::Response {
    match text.rsplit_once(' ') {
        Some((name, rank)) => freq_badge_parts(ui, name, rank, false, size, look),
        None => freq_badge_parts(ui, "", &text, false, size, look),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A popup with one (empty) level open, on an empty dictionaries folder.
    fn open_popup(ctx: &egui::Context, dir: &std::path::Path) -> Popup {
        let mut p = Popup::with_root(ctx, None, dir.to_path_buf());
        p.levels
            .push(empty_level(Origin::Page(Spot { spine: 0, src: 0 }), None));
        p
    }

    /// A popup level with no entries.
    fn empty_level(origin: Origin, anchor: Option<Rect>) -> Level {
        Level {
            origin,
            result: Arc::new(Lookup::default()),
            anchor,
            sentence: None,
            details: HashMap::new(),
            bars: HashSet::new(),
            heights: HashMap::new(),
            heights_key: (0, 0, 0),
            rect: None,
            raised: false,
            fresh: true,
            scroll_y: 0.0,
            drawn: (Vec::new(), Rect::NOTHING),
        }
    }

    fn next_frame(ctx: &egui::Context) {
        ctx.run_ui(Default::default(), |_| {})
            .textures_delta
            .clear();
    }

    fn group(head: &str, reading: &str) -> hanstat::dict::lookup::Group {
        let mut g = hanstat::dict::lookup::Group::unlisted(head);
        g.reading = reading.to_owned();
        g
    }

    #[test]
    fn the_header_shows_levels_counts_and_tones() {
        let ctx = egui::Context::default();
        let dir = tempfile::tempdir().unwrap();
        let mut p = open_popup(&ctx, dir.path());
        let mut lib = super::super::word_info::WordCounts::default();
        lib.add(&[("说话".into(), 40)]);
        lib.add(&[("說話".into(), 2)]);
        let mut book = super::super::word_info::WordCounts::default();
        book.add(&[("說話".into(), 2)]);
        p.lib_counts = Some(Arc::new(lib));
        p.book_counts = Some(Arc::new(book));
        p.level_lists = vec![
            hanstat::known::LevelList::Hsk,
            hanstat::known::LevelList::Tocfl,
        ];
        let i = p.header_info(&group("說話", "shuōhuà"), "說話");
        let levels: Vec<(&str, &str)> = i.levels.iter().map(|l| (l.0, l.1.as_str())).collect();
        assert_eq!(levels, [("HSK", "1"), ("TOCFL", "Novice 2")]);
        assert_eq!(
            i.counts.as_deref(),
            Some("2× in this book · 42× in 2 books")
        );
        let tones: Vec<u8> = i.tones.unwrap().into_iter().map(|t| t.1).collect();
        assert_eq!(tones, [1, 4]);
        // Pinyin, word, both or neither, each on its own setting.
        let on = |p: &Popup| {
            let i = p.header_info(&group("说话", "shuōhuà"), "说话");
            (i.tones.is_some(), i.reading_tones, i.word_tones)
        };
        assert_eq!(on(&p), (true, true, false));
        p.tone_colors_word = true;
        assert_eq!(on(&p), (true, true, true));
        p.tone_colors = false;
        assert_eq!(on(&p), (true, false, true));
        p.tone_colors_word = false;
        assert!(!on(&p).0);
        // No reading: plain.
        p.tone_colors = true;
        assert!(
            p.header_info(&group("说话", "说话"), "说话")
                .tones
                .is_none()
        );
        // Nothing known of it: nothing said.
        let i = p.header_info(&group("黛玉", ""), "黛玉");
        assert!(i.levels.is_empty() && i.counts.is_none() && i.looked_up.is_none());
        // Counts and lookups each hidden by their own setting.
        for t in [1, 2] {
            crate::reading_stats::looked_up("嘟囔", "ui-test", 1_700_000_000 + t, false);
        }
        let shown = |p: &Popup| {
            let i = p.header_info(&group("說話", "shuōhuà"), "嘟囔");
            (i.counts.is_some(), i.looked_up.is_some())
        };
        assert_eq!(shown(&p), (true, true));
        p.show_counts = false;
        assert_eq!(shown(&p), (false, true));
        p.show_lookups = false;
        assert_eq!(shown(&p), (false, false));
        p.show_counts = true;
        assert_eq!(shown(&p), (true, false));
    }

    #[test]
    fn tones_take_the_themes_colours() {
        let look = Look::of(&theme::THEMES[theme::index("catppuccin-mocha")]);
        let t = &theme::THEMES[theme::index("catppuccin-mocha")];
        let plain = Color32::GRAY;
        let reading = "xǐ huan";
        let tones = super::super::pinyin::tones(reading, 2).unwrap();
        let job = tone_job(egui::FontId::default(), reading, &tones, plain, &look);
        let parts: Vec<(&str, Color32)> = job
            .sections
            .iter()
            .map(|s| {
                (
                    &job.text[s.byte_range.start.0..s.byte_range.end.0],
                    s.format.color,
                )
            })
            .collect();
        // Tone 3, then the space and the neutral tone plain (one section).
        assert_eq!(parts, [("xǐ", look.tones[2]), (" huan", plain)]);
        // Tone 1–4: red, orange, green, blue as the theme has them.
        assert_eq!(
            look.tones[..4],
            [t.words[0], t.orange, t.words[4], t.words[1]]
        );
    }

    #[test]
    fn custom_tones_replace_the_theme_colours_and_roundtrip() {
        let look = Look::of(&theme::THEMES[theme::index("catppuccin-mocha")]);
        let custom = [[1, 2, 3], [4, 5, 6], [7, 8, 9], [10, 11, 12]];
        let customised = look.with_custom_tones(Some(custom));
        assert_eq!(
            customised.tones[..4],
            custom.map(|[r, g, b]| Color32::from_rgb(r, g, b))
        );
        assert_eq!(customised.tones[4], look.tones[4]);
        assert!(look.with_custom_tones(None) == look);

        let old: PopupSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(old.custom_tone_colors, None);
        let settings = PopupSettings {
            custom_tone_colors: Some(custom),
            ..PopupSettings::default()
        };
        let json = serde_json::to_string(&settings).unwrap();
        let back: PopupSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.custom_tone_colors, Some(custom));
    }

    #[test]
    fn the_word_takes_its_syllables_tones() {
        let look = Look::of(&theme::THEMES[theme::index("catppuccin-mocha")]);
        let tones = super::super::pinyin::tones("yīdiǎnr", 3).unwrap();
        // 一点儿 with a non-Han mark between: it keeps the headword colour and
        // doesn't use up a syllable.
        let job = word_job(egui::FontId::default(), "一·点儿", &tones, &look);
        let parts: Vec<(&str, Color32)> = job
            .sections
            .iter()
            .map(|s| {
                (
                    &job.text[s.byte_range.start.0..s.byte_range.end.0],
                    s.format.color,
                )
            })
            .collect();
        assert_eq!(
            parts,
            [
                ("一", look.tones[0]),
                ("·", look.text),
                ("点", look.tones[2]),
                ("儿", look.text),
            ]
        );
        assert!(
            job.sections
                .iter()
                .all(|s| s.format.valign == egui::Align::Center)
        );
    }

    #[test]
    fn a_page_lookup_counts_once_shown_a_second() {
        let ctx = egui::Context::default();
        let dir = tempfile::tempdir().unwrap();
        let mut p = open_popup(&ctx, dir.path());
        p.levels[0].result = Arc::new(Lookup {
            text: "说话".into(),
            groups: vec![group("说话", "shuōhuà")],
        });
        p.note_dwell(&ctx, 10.0);
        p.note_dwell(&ctx, 10.5);
        assert!(p.take_looked_up().is_empty(), "not yet");
        p.note_dwell(&ctx, 11.0);
        assert_eq!(p.take_looked_up(), [("说话".to_owned(), false)]);
        p.note_dwell(&ctx, 15.0);
        assert!(p.take_looked_up().is_empty(), "once per showing");
        // Another lookup starts again.
        p.levels[0].result = Arc::new(Lookup {
            text: "话".into(),
            groups: vec![group("话", "huà")],
        });
        p.note_dwell(&ctx, 16.0);
        p.note_dwell(&ctx, 17.5);
        assert_eq!(p.take_looked_up(), [("话".to_owned(), false)]);
    }

    #[test]
    fn scan_delay_is_the_setting() {
        let ctx = egui::Context::default();
        let dir = tempfile::tempdir().unwrap();
        let mut p = open_popup(&ctx, dir.path());
        let at = |src| Origin::Page(Spot { spine: 0, src });
        p.scan_delay = 0.3;
        assert!(!p.rested(at(1), LookupKey::None, 10.0, &ctx));
        assert!(!p.rested(at(1), LookupKey::None, 10.25, &ctx));
        assert!(p.rested(at(1), LookupKey::None, 10.31, &ctx));
        // A new character starts the wait again.
        assert!(!p.rested(at(2), LookupKey::None, 10.32, &ctx));
        // A key held never waits; no delay never waits.
        assert!(p.rested(at(3), LookupKey::Shift, 11.0, &ctx));
        p.scan_delay = 0.0;
        assert!(p.rested(at(4), LookupKey::None, 12.0, &ctx));
    }

    #[test]
    fn auto_hide_closes_after_its_delay_off_the_text() {
        let ctx = egui::Context::default();
        let dir = tempfile::tempdir().unwrap();
        let mut p = open_popup(&ctx, dir.path());
        // Off: the popup stays.
        for t in [0.0, 5.0] {
            p.off_text(t, &ctx);
            next_frame(&ctx);
        }
        assert!(p.is_open());
        p.auto_hide = Some(0.5);
        p.off_text(10.0, &ctx);
        next_frame(&ctx);
        p.off_text(10.4, &ctx);
        assert!(p.is_open());
        next_frame(&ctx);
        p.off_text(10.51, &ctx);
        assert!(!p.is_open(), "closed after 0.5 s off the text");
        // A frame back on the text (no off_text call) starts the count again.
        let mut p = open_popup(&ctx, dir.path());
        p.auto_hide = Some(0.5);
        p.off_text(20.0, &ctx);
        next_frame(&ctx);
        next_frame(&ctx);
        p.off_text(20.6, &ctx);
        assert!(p.is_open(), "the count started again");
        next_frame(&ctx);
        p.off_text(21.11, &ctx);
        assert!(!p.is_open());
        // A delay of 0 closes at once.
        let mut p = open_popup(&ctx, dir.path());
        p.auto_hide = Some(0.0);
        p.off_text(30.0, &ctx);
        assert!(!p.is_open());
    }

    #[test]
    fn auto_hide_closes_a_child_from_its_parent_not_the_parent_from_a_child() {
        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        let dir = tempfile::tempdir().unwrap();
        let look = Look::of(&theme::THEMES[0]);
        let mut p = open_popup(&ctx, dir.path());
        p.auto_hide = Some(0.5);
        p.anchor = Some(Rect::from_min_size(pos2(40.0, 40.0), vec2(16.0, 16.0)));
        let add_child = |p: &mut Popup| {
            p.levels.push(empty_level(
                Origin::Popup((0, 0, 0, 0)),
                Some(Rect::from_min_size(pos2(900.0, 700.0), vec2(16.0, 16.0))),
            ));
        };
        add_child(&mut p);
        let frame = |p: &mut Popup, at: Option<Pos2>, now: f64| {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1400.0, 1000.0))),
                events: at.map(egui::Event::PointerMoved).into_iter().collect(),
                ..Default::default()
            };
            ctx.run_ui(raw, |ui| {
                let params = test_popup_params(ui.ctx(), &look);
                p.ui(ui.ctx(), &params, false, true, LookupKey::Shift, now, None);
            })
            .textures_delta
            .clear();
        };
        frame(&mut p, None, 0.0);
        frame(&mut p, None, 0.0);
        let parent = p.levels[0].rect.unwrap();
        let child = p.levels[1].rect.unwrap();
        assert!(!parent.intersects(child), "{parent:?} {child:?}");
        // On the child: both stay.
        for t in [1.0, 2.0, 3.0, 4.0] {
            frame(&mut p, Some(child.center()), t);
        }
        assert_eq!(p.levels.len(), 2, "on the child, its parent stays");
        // Back on the parent: the child's count starts.
        frame(&mut p, Some(parent.center()), 10.0);
        frame(&mut p, Some(parent.center()), 10.4);
        assert_eq!(p.levels.len(), 2);
        frame(&mut p, Some(parent.center()), 10.51);
        assert_eq!(
            p.levels.len(),
            1,
            "the child closed after 0.5 s on the parent"
        );
        // The parent stays, the pointer on it.
        for t in [11.0, 12.0, 13.0] {
            frame(&mut p, Some(parent.center()), t);
        }
        assert!(p.is_open());
        // A frame on the child starts the count again.
        add_child(&mut p);
        frame(&mut p, None, 20.0);
        frame(&mut p, Some(parent.center()), 20.1);
        frame(&mut p, Some(child.center()), 20.4);
        frame(&mut p, Some(parent.center()), 20.5);
        frame(&mut p, Some(parent.center()), 20.9);
        assert_eq!(p.levels.len(), 2, "the count started again");
        frame(&mut p, Some(parent.center()), 21.01);
        assert_eq!(p.levels.len(), 1);
    }

    #[test]
    fn known_buttons_are_drawn() {
        // The three ✓ states on the popup's colours; pictures in
        // TTS_LAYOUT_OUT, if set.
        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        let look = Look::of(&theme::THEMES[0]);
        let mut screen = crate::raster::Screen::new();
        let size = vec2(200.0, 60.0);
        let states = [
            KnownButton::Unknown,
            KnownButton::Marked,
            KnownButton::From(hanstat::anki::Status::Mature),
        ];
        let mut glyphs = Vec::new();
        for i in 0..3 {
            let mut frame = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                    ..Default::default()
                },
                |ui| {
                    ui.painter().rect_filled(ui.max_rect(), 0.0, look.base);
                    for (gi, st) in states.iter().enumerate() {
                        let r = Rect::from_min_size(
                            pos2(20.0 + gi as f32 * 40.0, 16.0),
                            vec2(26.0, 26.0),
                        );
                        known_button(ui, r, gi, *st, None, &look);
                    }
                },
            );
            screen.absorb(&mut frame);
            if i == 2 {
                fn walk(s: &egui::Shape, out: &mut Vec<char>) {
                    match s {
                        egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                        egui::Shape::Text(t) => out.extend(t.galley.text().chars()),
                        _ => {}
                    }
                }
                frame
                    .shapes
                    .iter()
                    .for_each(|s| walk(&s.shape, &mut glyphs));
                if let Some(dir) = std::env::var_os("TTS_LAYOUT_OUT") {
                    let dir = std::path::PathBuf::from(dir);
                    std::fs::create_dir_all(&dir).unwrap();
                    screen
                        .picture(&ctx, &mut frame, size)
                        .write_png(&dir.join("known-buttons.png"))
                        .unwrap();
                }
            }
        }
        assert_eq!(
            glyphs
                .iter()
                .filter(|c| **c == super::super::icons::CHECK_CIRCLE)
                .count(),
            3
        );
    }

    #[test]
    fn known_buttons_put_your_marks_before_anki_and_lists() {
        let mut k = hanstat::anki::Knowledge::empty(false);
        k.add_listed(["学校"], "HSK".into());
        let marked: HashSet<String> = ["老师".to_owned()].into();
        let mut here = HashMap::new();
        let st = |here: &HashMap<String, bool>, w| known_of(here, &marked, Some(&k), w);
        assert_eq!(st(&here, "书包"), KnownButton::Unknown);
        assert_eq!(st(&here, "老师"), KnownButton::Marked);
        assert_eq!(
            st(&here, "学校"),
            KnownButton::From(hanstat::anki::Status::Listed)
        );
        // Changed here, before the app has saved it: shown at once.
        here.insert("书包".to_owned(), true);
        here.insert("老师".to_owned(), false);
        assert_eq!(st(&here, "书包"), KnownButton::Marked);
        assert_eq!(st(&here, "老师"), KnownButton::Unknown);
        assert_eq!(known_of(&here, &marked, None, "学校"), KnownButton::Unknown);
        // A word list's word can be marked not known; Anki's can't.
        use hanstat::anki::Status;
        assert!(KnownButton::From(Status::Listed).clickable());
        assert!(!KnownButton::From(Status::Young).clickable());
        assert!(!KnownButton::From(Status::Mature).clickable());
        assert!(KnownButton::Unknown.clickable() && KnownButton::Marked.clickable());
    }

    #[test]
    fn scans_stop_at_punctuation_and_blocks() {
        let c: Vec<char> = "他说：「约翰·史密斯来了。」\0下一段".chars().collect();
        assert_eq!(scan_text(&c, 0, 16), "他说");
        assert_eq!(scan_text(&c, 2, 16), "", "on punctuation: nothing");
        assert_eq!(scan_text(&c, 4, 16), "约翰·史密斯来了");
        assert_eq!(scan_text(&c, 4, 3), "约翰·");
        assert_eq!(scan_text(&c, 6, 16), "", "not from a middle dot");
        let end = c.iter().position(|x| *x == '\0').unwrap();
        assert_eq!(scan_text(&c, end - 1, 16), "");
        assert_eq!(scan_text(&c, end + 1, 16), "下一段");
        assert_eq!(scan_text(&c, 99, 16), "");
        let c: Vec<char> = "yyds 666".chars().collect();
        assert_eq!(scan_text(&c, 0, 16), "yyds");
    }

    #[test]
    fn korean_trace_reads_innermost_first() {
        assert_eq!(
            trace_line("먹다", &["-아/어요", "-았/었-"]),
            "먹다 + -았/었- + -아/어요"
        );
    }

    #[test]
    fn korean_scans_go_over_single_spaces() {
        let c: Vec<char> = "가격 인상이  컸다. 그 후 a".chars().collect();
        assert_eq!(scan_text(&c, 0, 24), "가격 인상이");
        // Not ending in a space at the limit.
        assert_eq!(scan_text(&c, 0, 3), "가격");
        assert_eq!(scan_text(&c, 0, 4), "가격 인");
        assert_eq!(scan_text(&c, 3, 24), "인상이");
        let at = c.iter().position(|&x| x == '그').unwrap();
        // Not before a letter that is no syllable.
        assert_eq!(scan_text(&c, at, 24), "그 후");
        // Chinese text still stops at a space.
        let c: Vec<char> = "他 说".chars().collect();
        assert_eq!(scan_text(&c, 0, 16), "他");
    }

    /// Frequency badges after a long headword: a badge that does not fit in
    /// what is left of the line starts the next line whole, one line high.
    /// (They used to wrap a letter a line in the leftover width, and the
    /// header grew taller than the popup.) Checked against the font's own
    /// row height, as CI's fonts differ from Windows'.
    #[test]
    fn freq_badges_wrap_whole() {
        let names = ["Danmei", "BLCUcoll", "BLCUlit", "SUBTLEX-CH", "Wordfreq"];
        let size = 18.0;
        let look = Look::of(&theme::THEMES[0]);
        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        for width in [520.0_f32, 300.0, 200.0] {
            // What a headword and reading leave: 40 px of the first line.
            for lead in [width - 40.0, 0.0] {
                let mut rects = vec![];
                let mut left = 0.0;
                let mut row_h = 0.0;
                for _ in 0..2 {
                    rects.clear();
                    let input = egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 1000.0))),
                        ..Default::default()
                    };
                    let mut out = ctx.run_ui(input, |ui| {
                        ui.allocate_ui_with_layout(
                            vec2(width, 20.0),
                            egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true),
                            |ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                left = ui.max_rect().left();
                                row_h = ui.fonts_mut(|f| {
                                    f.row_height(&egui::FontId::proportional(
                                        size * FREQ_FONT_SCALE,
                                    ))
                                });
                                if lead > 0.0 {
                                    ui.allocate_exact_size(vec2(lead, size), Sense::hover());
                                }
                                for n in names {
                                    rects.push(
                                        freq_badge(ui, format!("{n} 26819"), size, &look).rect,
                                    );
                                }
                            },
                        );
                    });
                    out.textures_delta.clear();
                }
                for (n, r) in names.iter().zip(&rects) {
                    assert!(
                        r.height() <= row_h + 2.0 * FREQ_PAD_Y + 2.0,
                        "width {width}, lead {lead}: {n} is {} tall, one line is {row_h}",
                        r.height()
                    );
                    assert!(
                        r.right() <= left + width + 0.5,
                        "width {width}: {n} sticks out"
                    );
                }
                if lead > 0.0 {
                    assert!(
                        (rects[0].left() - left).abs() < 0.5,
                        "width {width}: the first badge starts the next line: {:?}",
                        rects[0]
                    );
                }
            }
        }
    }

    #[test]
    fn dark_chips_and_borders_harmonise_with_theme() {
        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        ctx.run_ui(Default::default(), |_| {})
            .textures_delta
            .clear();
        let family = super::super::fonts::fixed(&ctx);
        let dict = DictInfo {
            id: "test-custom".into(),
            title: "Custom".into(),
            dir: std::path::PathBuf::new(),
            styles: r#"
                [data-sc-custom="chip"] {
                    display: inline-block;
                    background: #111;
                    border: 1px solid #454545;
                    border-radius: 4px;
                    padding: 2px 4px;
                    color: white;
                }
            "#
            .into(),
            collapsed: false,
            has_freq: false,
            korean: false,
            pron: false,
        };
        let gloss = hanstat::dict::lookup::Gloss {
            def_tags: String::new(),
            term_tags: String::new(),
            forms: Vec::new(),
            scripts: Default::default(),
            json: Ok(
                r#"[{"type":"structured-content","content":{"tag":"span","data":{"custom":"chip"},"content":"名"}}]"#
                    .into(),
            ),
        };
        let mut renderer = Renderer::new();
        for id in ["catppuccin-mocha", "catppuccin-latte"] {
            let th = &theme::THEMES[theme::index(id)];
            let look = Look::of(th);
            renderer.set_look(&look);
            let params = Params {
                base: 16.0,
                content_w: 320.0,
                page_h: 1.0e6,
                line_spacing: 1.42,
                paragraph_spacing: None,
                squeeze_punct: true,
                latin_gap: true,
                fonts: super::super::fonts::Installed {
                    kai: family.clone(),
                    serif: family.clone(),
                    sans: family.clone(),
                    serif_vert: Default::default(),
                    sans_vert: Default::default(),
                    kai_vert: Default::default(),
                    variants: Default::default(),
                    body_weight: None,
                    key: Default::default(),
                },
                serif_default: false,
                text: look.ink,
                link: look.link,
                rule: look.border,
                page: look.base,
                dark: look.dark,
                vertical: false,
                ko_breaks: super::super::layout::KoBreaks::Auto,
                ko_indent: Default::default(),
                popup: Some(super::super::layout::PopupColors {
                    surface: look.surface0,
                    border: look.border,
                }),
            };
            let entry = renderer.part(
                &ctx,
                &dict,
                std::slice::from_ref(&gloss),
                &HashSet::new(),
                &params,
            );
            let mut saw_fill = false;
            let mut saw_frame = false;
            for item in &entry.layout.items {
                match item {
                    super::super::layout::Item::Fill { color, .. } => {
                        saw_fill = true;
                        assert_eq!(
                            *color, look.surface0,
                            "{id}: #111 chip fill should map to theme surface0, got {color:?}"
                        );
                    }
                    super::super::layout::Item::Frame { color, .. } => {
                        saw_frame = true;
                        assert_eq!(
                            *color, look.border,
                            "{id}: #454545 border should map to theme border, got {color:?}"
                        );
                    }
                    _ => {}
                }
            }
            assert!(saw_fill && saw_frame, "{id}: expected chip fill and frame");
        }
    }

    fn entry_galleys(entry: &super::super::render::Entry) -> Vec<Arc<egui::Galley>> {
        let mut out = Vec::new();
        for item in &entry.layout.items {
            if let super::super::layout::Item::Text { galley, faux, .. } = item {
                out.push(galley.clone());
                if let Some((fg, _)) = faux {
                    out.push(fg.clone());
                }
            }
        }
        out
    }

    fn assert_entry_uvs_fresh(ctx: &egui::Context, entry: &super::super::render::Entry, why: &str) {
        let galleys = entry_galleys(entry);
        assert!(!galleys.is_empty(), "{why}: expected text galleys in entry");
        let uvs = |g: &egui::Galley| {
            g.rows
                .iter()
                .flat_map(|row| row.glyphs.iter().map(|gl| gl.uv_rect))
                .collect::<Vec<_>>()
        };
        ctx.fonts_mut(|f| {
            for g in &galleys {
                let fresh = f.layout_job((*g.job).clone());
                assert_eq!(
                    uvs(g),
                    uvs(&fresh),
                    "{why}: cached popup galley {:?} has stale atlas UVs",
                    g.text()
                );
            }
        });
    }

    fn test_popup_params(ctx: &egui::Context, look: &Look) -> Params {
        let family = super::super::fonts::fixed(ctx);
        Params {
            base: 16.0,
            content_w: 320.0,
            page_h: 1.0e6,
            line_spacing: 1.42,
            paragraph_spacing: None,
            squeeze_punct: true,
            latin_gap: true,
            fonts: super::super::fonts::Installed {
                kai: family.clone(),
                serif: family.clone(),
                sans: family.clone(),
                serif_vert: Default::default(),
                sans_vert: Default::default(),
                kai_vert: Default::default(),
                variants: Default::default(),
                body_weight: None,
                key: Default::default(),
            },
            serif_default: false,
            text: look.ink,
            link: look.link,
            rule: look.border,
            page: look.base,
            dark: look.dark,
            vertical: false,
            ko_breaks: super::super::layout::KoBreaks::Auto,
            ko_indent: Default::default(),
            popup: Some(super::super::layout::PopupColors {
                surface: look.surface0,
                border: look.border,
            }),
        }
    }

    fn test_cedict_entry() -> (DictInfo, Vec<hanstat::dict::lookup::Gloss>) {
        let dict = DictInfo {
            id: "cc-cedict".into(),
            title: "CC-CEDICT [2026-11-28]".into(),
            dir: std::path::PathBuf::new(),
            styles: String::new(),
            collapsed: false,
            has_freq: false,
            korean: false,
            pron: false,
        };
        let glossaries = vec![
            hanstat::dict::lookup::Gloss {
                def_tags: String::new(),
                term_tags: String::new(),
                forms: Vec::new(),
                scripts: Default::default(),
                json: Ok(r#"["founder (of a craft, religious sect etc)"]"#.into()),
            },
            hanstat::dict::lookup::Gloss {
                def_tags: String::new(),
                term_tags: String::new(),
                forms: Vec::new(),
                scripts: Default::default(),
                json: Ok(r#"["ancestor","forefather","surname Zu"]"#.into()),
            },
        ];
        (dict, glossaries)
    }

    #[test]
    fn popup_renderer_caches_across_steady_frames_and_invalidates_on_atlas_resets() {
        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        let (dict, glossaries) = test_cedict_entry();
        let look = Look::of(&theme::THEMES[theme::index("catppuccin-mocha")]);
        let mut renderer = Renderer::new();
        renderer.set_look(&look);
        let open = HashSet::new();

        let run_raw = |max_side: Option<usize>, ppp: f32| {
            let mut raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))),
                max_texture_side: max_side,
                ..Default::default()
            };
            raw.viewports
                .entry(egui::ViewportId::ROOT)
                .or_default()
                .native_pixels_per_point = Some(ppp);
            raw
        };

        // 1. Steady frames reuse the cached Entry (no spurious invalidations).
        ctx.set_theme(egui::ThemePreference::Dark);
        let mut first = None;
        let mut second = None;
        for slot in [&mut first, &mut second] {
            let mut out = ctx.run_ui(run_raw(Some(2048), 1.0), |ui| {
                let params = test_popup_params(ui.ctx(), &look);
                *slot = Some(renderer.part(ui.ctx(), &dict, &glossaries, &open, &params));
            });
            out.textures_delta.clear();
        }
        assert!(
            Arc::ptr_eq(first.as_ref().unwrap(), second.as_ref().unwrap()),
            "steady frames should hit Renderer::cache"
        );

        // 2. Switching app/reader theme Dark -> Light while popup theme stays fixed
        //    ("catppuccin-mocha") resets egui's font atlas via TextOptions.
        ctx.set_theme(egui::ThemePreference::Light);
        let mut out = ctx.run_ui(run_raw(Some(2048), 1.0), |ui| {
            // Shift glyph packing offsets before laying out the popup entry.
            let _ = ui.painter().layout_no_wrap(
                "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ!?@#$%^&*()".to_owned(),
                egui::FontId::proportional(22.0),
                Color32::BLACK,
            );
            let params = test_popup_params(ui.ctx(), &look);
            let e = renderer.part(ui.ctx(), &dict, &glossaries, &open, &params);
            assert_entry_uvs_fresh(ui.ctx(), &e, "fixed popup theme after Dark -> Light");
        });
        out.textures_delta.clear();

        // 3. Round-trip theme switch Light -> Dark -> Light while the popup is CLOSED,
        //    refilling the new atlas past the old fill ratio before reopening.
        let mut before_close_fill = 0.0f32;
        let mut out = ctx.run_ui(run_raw(Some(2048), 1.0), |ui| {
            let params = test_popup_params(ui.ctx(), &look);
            let _ = renderer.part(ui.ctx(), &dict, &glossaries, &open, &params);
            before_close_fill = ui.ctx().fonts(|f| f.font_atlas_fill_ratio());
        });
        out.textures_delta.clear();

        ctx.set_theme(egui::ThemePreference::Dark);
        ctx.run_ui(run_raw(Some(2048), 1.0), |_| {})
            .textures_delta
            .clear();
        ctx.set_theme(egui::ThemePreference::Light);
        let mut out = ctx.run_ui(run_raw(Some(2048), 1.0), |ui| {
            for sz in [12.0, 15.0, 18.0, 22.0, 26.0, 30.0] {
                let _ = ui.painter().layout_no_wrap(
                    "祖师天地玄黄宇宙洪荒日月盈昃辰宿列张0123456789abcdef".to_owned(),
                    egui::FontId::proportional(sz),
                    Color32::BLACK,
                );
            }
            assert!(
                ui.ctx().fonts(|f| f.font_atlas_fill_ratio()) >= before_close_fill,
                "expected refilled atlas to exceed previous fill ratio"
            );
            let params = test_popup_params(ui.ctx(), &look);
            let e = renderer.part(ui.ctx(), &dict, &glossaries, &open, &params);
            assert_entry_uvs_fresh(
                ui.ctx(),
                &e,
                "popup reopened after closed Light -> Dark -> Light round-trip",
            );
        });
        out.textures_delta.clear();

        // 4. Calling ctx.set_fonts (e.g. opening a book or changing text scale)
        //    recreates Fonts with a fresh empty atlas.
        let (defs, _installed) = super::super::fonts::definitions(&[], "", "", "", 99);
        ctx.set_fonts(defs);
        let mut out = ctx.run_ui(run_raw(Some(2048), 1.0), |ui| {
            let _ = ui.painter().layout_no_wrap(
                "QWERTYUIOPASDFGHJKLZXCVBNM9876543210".to_owned(),
                egui::FontId::proportional(24.0),
                Color32::BLACK,
            );
            let params = test_popup_params(ui.ctx(), &look);
            let e = renderer.part(ui.ctx(), &dict, &glossaries, &open, &params);
            assert_entry_uvs_fresh(ui.ctx(), &e, "after ctx.set_fonts rebuild");
        });
        out.textures_delta.clear();

        // 5. DPI / pixels_per_point change (moving window to another monitor).
        let mut out = ctx.run_ui(run_raw(Some(2048), 2.0), |ui| {
            let params = test_popup_params(ui.ctx(), &look);
            let e = renderer.part(ui.ctx(), &dict, &glossaries, &open, &params);
            assert_entry_uvs_fresh(ui.ctx(), &e, "after pixels_per_point 1.0 -> 2.0");
            for g in entry_galleys(&e) {
                assert_eq!(g.pixels_per_point, 2.0);
            }
        });
        out.textures_delta.clear();
    }

    #[test]
    fn popup_renderer_invalidates_after_atlas_80_percent_autoclear_while_closed() {
        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        let (dict, glossaries) = test_cedict_entry();
        let look = Look::of(&theme::THEMES[theme::index("catppuccin-mocha")]);
        let mut renderer = Renderer::new();
        renderer.set_look(&look);
        let open = HashSet::new();
        let raw = || egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))),
            max_texture_side: Some(1024),
            ..Default::default()
        };

        // Cache popup entry while atlas is nearly empty.
        let mut initial_fill = 0.0f32;
        ctx.run_ui(raw(), |ui| {
            let params = test_popup_params(ui.ctx(), &look);
            let e = renderer.part(ui.ctx(), &dict, &glossaries, &open, &params);
            assert_entry_uvs_fresh(ui.ctx(), &e, "initial popup entry");
            initial_fill = ui.ctx().fonts(|f| f.font_atlas_fill_ratio());
        })
        .textures_delta
        .clear();

        // Keep popup closed and fill the 1024x1024 atlas past 80% so epaint auto-clears it.
        let sample = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789!@#$%^&*()_+-=[]{}|;:',.<>?/~`";
        let mut cleared = false;
        let mut prev_fill = initial_fill;
        for step in 0..40 {
            let mut cur_fill = 0.0f32;
            ctx.run_ui(raw(), |ui| {
                let start_fill = ui.ctx().fonts(|f| f.font_atlas_fill_ratio());
                if start_fill < prev_fill {
                    cleared = true;
                }
                if !cleared {
                    for k in 0..6 {
                        let sz = 28.0 + (step * 6 + k) as f32 * 2.5;
                        let _ = ui.painter().layout_no_wrap(
                            sample.to_owned(),
                            egui::FontId::proportional(sz),
                            Color32::WHITE,
                        );
                    }
                } else {
                    // Refill the fresh atlas past `initial_fill` with different glyphs first.
                    for sz in [14.0, 18.0, 22.0, 26.0, 30.0] {
                        let _ = ui.painter().layout_no_wrap(
                            "9876543210ZYXWVUTSRQPONMLKJIHGFEDCBA".to_owned(),
                            egui::FontId::proportional(sz),
                            Color32::WHITE,
                        );
                    }
                }
                cur_fill = ui.ctx().fonts(|f| f.font_atlas_fill_ratio());
            })
            .textures_delta
            .clear();
            prev_fill = cur_fill;
            if cleared {
                break;
            }
        }
        assert!(cleared, "expected epaint atlas to auto-clear past 80% fill");
        assert!(
            prev_fill >= initial_fill,
            "expected refilled atlas ({prev_fill}) >= initial fill ({initial_fill})"
        );

        // Reopen the popup and verify cached galleys were invalidated despite higher fill_ratio.
        ctx.run_ui(raw(), |ui| {
            let params = test_popup_params(ui.ctx(), &look);
            let e = renderer.part(ui.ctx(), &dict, &glossaries, &open, &params);
            assert_entry_uvs_fresh(ui.ctx(), &e, "after >80% atlas auto-clear while closed");
        })
        .textures_delta
        .clear();
    }
}
