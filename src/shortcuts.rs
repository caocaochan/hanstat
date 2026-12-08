//! Keyboard shortcuts: what each one does, its default keys, and the keys
//! chosen instead in the Settings window (⚙), saved in `settings.json` as
//! [`hanstat::settings::Settings::shortcuts`]: only those that differ from
//! the default, so a new default reaches everyone who kept the old one.
//!
//! Keys are matched exactly (Ctrl+K does not fire on Ctrl+Shift+K). "Ctrl" is
//! egui's `command`: Ctrl, or ⌘ on a Mac.

use eframe::egui::{self, Event, Key, KeyboardShortcut, Modifiers};
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Open,
    Home,
    Library,
    Filter,
    Overview,
    Characters,
    Words,
    Sections,
    Suggestions,
    Notes,
    ReadWords,
    NextTab,
    PrevTab,
    KnownWords,
    Anki,
    ForcedWords,
    Settings,
    CloseWindow,
    MarkKnown,
}

const N: usize = Action::ALL.len();

impl Action {
    pub const ALL: [Action; 19] = [
        Action::Open,
        Action::Home,
        Action::Library,
        Action::Filter,
        Action::Overview,
        Action::Characters,
        Action::Words,
        Action::Sections,
        Action::Suggestions,
        Action::Notes,
        Action::ReadWords,
        Action::NextTab,
        Action::PrevTab,
        Action::KnownWords,
        Action::Anki,
        Action::ForcedWords,
        Action::Settings,
        Action::CloseWindow,
        Action::MarkKnown,
    ];

    /// Its key in `settings.json`.
    fn id(self) -> &'static str {
        match self {
            Action::Open => "open",
            Action::Home => "home",
            Action::Library => "library",
            Action::Filter => "filter",
            Action::Overview => "tab-overview",
            Action::Characters => "tab-characters",
            Action::Words => "tab-words",
            Action::Sections => "tab-sections",
            Action::Suggestions => "tab-suggestions",
            Action::Notes => "tab-notes",
            Action::ReadWords => "tab-reading",
            Action::NextTab => "tab-next",
            Action::PrevTab => "tab-previous",
            Action::KnownWords => "known-words",
            Action::Anki => "anki",
            Action::ForcedWords => "forced-words",
            Action::Settings => "settings",
            Action::CloseWindow => "close-window",
            Action::MarkKnown => "mark-known",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Action::Open => "Add books…",
            Action::Home => "Home",
            Action::Library => "Library",
            Action::Filter => "Search box",
            Action::Overview => "Overview tab",
            Action::Characters => "Characters tab",
            Action::Words => "Words tab",
            Action::Sections => "Sections tab",
            Action::Suggestions => "Name suggestions tab",
            Action::Notes => "Book information",
            Action::ReadWords => "Words learned from reading",
            Action::NextTab => "Next tab",
            Action::PrevTab => "Previous tab",
            Action::KnownWords => "Known words",
            Action::Anki => "Anki",
            Action::ForcedWords => "Names & terms",
            Action::Settings => "Settings window",
            Action::CloseWindow => "Close the front window",
            Action::MarkKnown => "Mark the selected word known",
        }
    }

    /// More on what it does, for its row's hover text.
    pub fn hover(self) -> Option<&'static str> {
        Some(match self {
            Action::Filter => {
                "Search the current word or character list, or filter the Library. From other book tabs, open Words."
            }
            Action::NextTab | Action::PrevTab => {
                "The book's tabs, or the Library's while it is shown."
            }
            Action::CloseWindow => {
                "The window in front of the others (Vocabulary, Settings, Mark as read). \
                 In a text box, the first press leaves the box."
            }
            Action::MarkKnown => "In the Words tab, or unmark it.",
            Action::Home => {
                "The start page: the book you're reading, today's reading and your totals."
            }
            Action::Overview
            | Action::Characters
            | Action::Words
            | Action::Sections
            | Action::Suggestions
            | Action::Notes
            | Action::ReadWords => "Also leaves the Library for the open book.",
            _ => return None,
        })
    }

    fn default_keys(self) -> Option<KeyboardShortcut> {
        let ctrl = Modifiers::COMMAND;
        let (m, k) = match self {
            Action::Open => (ctrl, Key::O),
            Action::Home => (ctrl, Key::H),
            Action::Library => (ctrl, Key::L),
            Action::Filter => (ctrl, Key::F),
            Action::Overview => (ctrl, Key::Num1),
            Action::Characters => (ctrl, Key::Num2),
            Action::Words => (ctrl, Key::Num3),
            Action::Sections => (ctrl, Key::Num4),
            Action::Suggestions => (ctrl, Key::Num5),
            Action::Notes => (ctrl, Key::Num6),
            Action::ReadWords => (ctrl, Key::Num7),
            Action::NextTab => (ctrl, Key::PageDown),
            Action::PrevTab => (ctrl, Key::PageUp),
            Action::KnownWords => (ctrl, Key::K),
            Action::Anki => (ctrl | Modifiers::SHIFT, Key::K),
            Action::ForcedWords => (ctrl, Key::D),
            Action::Settings => (ctrl, Key::Comma),
            Action::CloseWindow => (Modifiers::NONE, Key::Escape),
            Action::MarkKnown => (Modifiers::NONE, Key::A),
        };
        Some(KeyboardShortcut::new(m, k))
    }

    /// Handled where it applies (the Words table), not by [`Shortcuts::pressed`].
    fn local(self) -> bool {
        self == Action::MarkKnown
    }

    fn index(self) -> usize {
        Action::ALL.iter().position(|&a| a == self).unwrap()
    }
}

pub struct Shortcuts {
    keys: [Option<KeyboardShortcut>; N],
}

impl Default for Shortcuts {
    fn default() -> Self {
        Shortcuts {
            keys: Action::ALL.map(Action::default_keys),
        }
    }
}

impl Shortcuts {
    /// From the changes saved in `settings.json` (an unknown action or keys
    /// that don't parse keep the default; an empty string means none).
    pub fn from_saved(saved: &BTreeMap<String, String>) -> Self {
        let mut s = Shortcuts::default();
        for a in Action::ALL {
            if let Some(v) = saved.get(a.id()) {
                if v.is_empty() {
                    s.keys[a.index()] = None;
                } else if let Some(k) = parse(v) {
                    s.keys[a.index()] = Some(k);
                }
            }
        }
        // Two actions on the same keys (a new default the user had already
        // chosen for something else, or a hand edit): the keys chosen win
        // over a default, else the first action keeps them.
        let chosen = |a: Action| saved.contains_key(a.id());
        for i in 0..N {
            for j in i + 1..N {
                if s.keys[i].is_some() && s.keys[j] == s.keys[i] {
                    let (a, b) = (Action::ALL[i], Action::ALL[j]);
                    let lose = if chosen(b) && !chosen(a) { a } else { b };
                    s.keys[lose.index()] = None;
                }
            }
        }
        s
    }

    /// What to save: the actions whose keys differ from the default.
    pub fn to_saved(&self) -> BTreeMap<String, String> {
        Action::ALL
            .into_iter()
            .filter(|&a| !self.is_default(a))
            .map(|a| {
                (
                    a.id().to_owned(),
                    self.get(a).map(format).unwrap_or_default(),
                )
            })
            .collect()
    }

    pub fn get(&self, a: Action) -> Option<KeyboardShortcut> {
        self.keys[a.index()]
    }

    pub fn is_default(&self, a: Action) -> bool {
        self.get(a) == a.default_keys()
    }

    /// Give `a` these keys, taking them from the action that had them, which is returned.
    pub fn set(&mut self, a: Action, keys: Option<KeyboardShortcut>) -> Option<Action> {
        let taken = keys.and_then(|k| {
            Action::ALL
                .into_iter()
                .find(|&b| b != a && self.get(b) == Some(k))
        });
        if let Some(b) = taken {
            self.keys[b.index()] = None;
        }
        self.keys[a.index()] = keys;
        taken
    }

    /// The keys as shown (Ctrl+K; ⌘K on a Mac).
    pub fn text(&self, ctx: &egui::Context, a: Action) -> Option<String> {
        self.get(a).map(|k| display(ctx, k))
    }

    /// `text` with " (keys)" after it, for a button's hover text.
    pub fn hint(&self, ctx: &egui::Context, a: Action, text: &str) -> String {
        match self.text(ctx, a) {
            Some(k) => format!("{text} ({k})"),
            None => text.to_owned(),
        }
    }

    /// The actions whose keys were pressed this frame (taking those key
    /// presses). With `plain_blocked` (a text box is being typed in, or a
    /// menu is open) keys without Ctrl or Alt are left alone: they type, or
    /// close the menu.
    pub fn pressed(&self, ctx: &egui::Context, plain_blocked: bool) -> Vec<Action> {
        ctx.input_mut(|i| {
            Action::ALL
                .into_iter()
                .filter(|a| !a.local())
                .filter(|&a| {
                    self.get(a).is_some_and(|k| {
                        let plain = !(k.modifiers.command || k.modifiers.ctrl || k.modifiers.alt);
                        !(plain && plain_blocked) && consume(i, k)
                    })
                })
                .collect()
        })
    }

    /// Take a press of `a`'s keys this frame, if there was one.
    pub fn consume(&self, ctx: &egui::Context, a: Action) -> bool {
        self.get(a)
            .is_some_and(|k| ctx.input_mut(|i| consume(i, k)))
    }
}

/// Keys as shown: egui's names, but `Ctrl+,` and `Page Down` rather than
/// `Ctrl+Comma` and `PageDown` (a Mac has its symbols: ⌘,).
pub fn display(ctx: &egui::Context, k: KeyboardShortcut) -> String {
    if ctx.os().is_mac() {
        return ctx.format_shortcut(&k);
    }
    let key = match k.logical_key {
        Key::Escape => "Esc",
        Key::PageUp => "Page Up",
        Key::PageDown => "Page Down",
        Key::ArrowUp | Key::ArrowDown | Key::ArrowLeft | Key::ArrowRight => {
            k.logical_key.symbol_or_name()
        }
        Key::Comma
        | Key::Period
        | Key::Semicolon
        | Key::Colon
        | Key::Slash
        | Key::Backslash
        | Key::Minus
        | Key::Plus
        | Key::Equals
        | Key::OpenBracket
        | Key::CloseBracket
        | Key::Backtick
        | Key::Quote => k.logical_key.symbol_or_name(),
        other => other.name(),
    };
    let mods = egui::ModifierNames::NAMES.format(&k.modifiers, false);
    if mods.is_empty() {
        key.to_owned()
    } else {
        format!("{mods}+{key}")
    }
}

/// Take the presses of exactly these keys (repeats included); whether there were any.
fn consume(i: &mut egui::InputState, k: KeyboardShortcut) -> bool {
    let mut hit = false;
    i.events.retain(|e| {
        let m = matches!(e, Event::Key { key, pressed: true, modifiers, .. }
            if *key == k.logical_key && modifiers.matches_exact(k.modifiers));
        hit |= m;
        !m
    });
    hit
}

/// Pressed modifiers as a pattern: Ctrl (⌘ on a Mac) as `command`, the
/// Mac's Control key as `ctrl`.
fn pattern(m: Modifiers) -> Modifiers {
    Modifiers {
        alt: m.alt,
        shift: m.shift,
        command: m.command,
        ctrl: m.ctrl && !m.command,
        mac_cmd: false,
    }
}

/// As saved: `Ctrl+Shift+K` (`MacCtrl` for a Mac's Control key).
fn format(k: KeyboardShortcut) -> String {
    let m = k.modifiers;
    let mut s = String::new();
    for (on, name) in [
        (m.command, "Ctrl"),
        (m.ctrl, "MacCtrl"),
        (m.alt, "Alt"),
        (m.shift, "Shift"),
    ] {
        if on {
            s.push_str(name);
            s.push('+');
        }
    }
    s + k.logical_key.name()
}

fn parse(s: &str) -> Option<KeyboardShortcut> {
    let (mods, key) = match s.rsplit_once('+') {
        // "Ctrl++": the key is +.
        Some((m, "")) => (m.strip_suffix('+')?, "+"),
        Some((m, k)) => (m, k),
        None => ("", s),
    };
    let mut m = Modifiers::NONE;
    for part in mods.split('+').filter(|p| !p.is_empty()) {
        match part {
            "Ctrl" | "Cmd" => m.command = true,
            "MacCtrl" => m.ctrl = true,
            "Alt" => m.alt = true,
            "Shift" => m.shift = true,
            _ => return None,
        }
    }
    Some(KeyboardShortcut::new(m, Key::from_name(key)?))
}

/// What a press means while new keys are being chosen for an action.
pub enum Captured {
    /// Nothing pressed yet.
    Waiting,
    /// Esc: keep the old keys.
    Cancel,
    Keys(KeyboardShortcut),
    /// Keys that can't be used, and why.
    Refused(String),
}

/// Shift, Ctrl, Alt or the Windows key (either side). egui 0.37 sends these
/// as key events of their own (`Key::ShiftLeft`…) when pressed alone.
pub fn is_modifier_key(key: Key) -> bool {
    matches!(
        key,
        Key::ShiftLeft
            | Key::ShiftRight
            | Key::ControlLeft
            | Key::ControlRight
            | Key::AltLeft
            | Key::AltRight
            | Key::SuperLeft
            | Key::SuperRight
    )
}

/// The first key pressed this frame (with its modifiers), not counting a
/// modifier pressed on its own (Ctrl before the F of Ctrl+F); takes every key
/// and text event so that they don't act on anything else.
fn take_first_press(ctx: &egui::Context) -> Option<KeyboardShortcut> {
    ctx.input_mut(|i| {
        let first = i.events.iter().find_map(|e| match e {
            Event::Key {
                key,
                pressed: true,
                repeat: false,
                modifiers,
                ..
            } if !is_modifier_key(*key) => Some(KeyboardShortcut::new(pattern(*modifiers), *key)),
            _ => None,
        });
        i.events.retain(|e| {
            !matches!(
                e,
                Event::Key { .. } | Event::Text(_) | Event::Copy | Event::Cut | Event::Paste(_)
            )
        });
        first
    })
}

/// The keys pressed while choosing them; takes every key and text event this
/// frame so that they don't act on anything else.
pub fn capture(ctx: &egui::Context) -> Captured {
    let first = take_first_press(ctx);
    let Some(k) = first else {
        return Captured::Waiting;
    };
    if k.logical_key == Key::Escape && k.modifiers.is_none() {
        return Captured::Cancel;
    }
    match reserved(k) {
        Some(why) => Captured::Refused(format!("{} {why}", display(ctx, k))),
        None => Captured::Keys(k),
    }
}

/// Capture a key press for a reader shortcut (allows plain navigation keys
/// such as arrows, Space, Enter, Backspace, PageUp/Down, Home/End).
pub fn capture_reader(ctx: &egui::Context) -> Captured {
    let first = take_first_press(ctx);
    let Some(k) = first else {
        return Captured::Waiting;
    };
    if k.logical_key == Key::Escape && k.modifiers.is_none() {
        return Captured::Cancel;
    }
    let m = k.modifiers;
    let plain = m.is_none();
    if k.logical_key == Key::Tab && (plain || m == Modifiers::SHIFT) {
        return Captured::Refused(format!(
            "{} moves between buttons and boxes.",
            display(ctx, k)
        ));
    }
    Captured::Keys(k)
}

/// Customizable keyboard actions inside the EPUB reader.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ReaderAction {
    NextPage,
    PrevPage,
    ChapterStart,
    ChapterEnd,
    Search,
    PauseTiming,
    ToggleTts,
    NextSentence,
    PrevSentence,
    RestartSentence,
    MarkKnown,
    ForceName,
    PopupScrollDown,
    PopupScrollUp,
    VnBacklog,
    VnHideCard,
    VnTranslate,
    VnReplay,
    ToggleSettings,
    ToggleStats,
    CloseReader,
}

const RN: usize = ReaderAction::ALL.len();

impl ReaderAction {
    pub const ALL: [ReaderAction; 21] = [
        ReaderAction::NextPage,
        ReaderAction::PrevPage,
        ReaderAction::ChapterStart,
        ReaderAction::ChapterEnd,
        ReaderAction::Search,
        ReaderAction::PauseTiming,
        ReaderAction::ToggleTts,
        ReaderAction::NextSentence,
        ReaderAction::PrevSentence,
        ReaderAction::RestartSentence,
        ReaderAction::MarkKnown,
        ReaderAction::ForceName,
        ReaderAction::PopupScrollDown,
        ReaderAction::PopupScrollUp,
        ReaderAction::VnBacklog,
        ReaderAction::VnHideCard,
        ReaderAction::VnTranslate,
        ReaderAction::VnReplay,
        ReaderAction::ToggleSettings,
        ReaderAction::ToggleStats,
        ReaderAction::CloseReader,
    ];

    fn id(self) -> &'static str {
        match self {
            ReaderAction::NextPage => "next-page",
            ReaderAction::PrevPage => "prev-page",
            ReaderAction::ChapterStart => "chapter-start",
            ReaderAction::ChapterEnd => "chapter-end",
            ReaderAction::Search => "search",
            ReaderAction::PauseTiming => "pause-timing",
            ReaderAction::ToggleTts => "tts-pause",
            ReaderAction::NextSentence => "tts-next",
            ReaderAction::PrevSentence => "tts-prev",
            ReaderAction::RestartSentence => "tts-restart",
            ReaderAction::MarkKnown => "popup-mark-known",
            ReaderAction::ForceName => "popup-force-name",
            ReaderAction::PopupScrollDown => "popup-scroll-down",
            ReaderAction::PopupScrollUp => "popup-scroll-up",
            ReaderAction::VnBacklog => "vn-backlog",
            ReaderAction::VnHideCard => "vn-hide-card",
            ReaderAction::VnTranslate => "vn-translate",
            ReaderAction::VnReplay => "vn-replay",
            ReaderAction::ToggleSettings => "toggle-settings",
            ReaderAction::ToggleStats => "toggle-stats",
            ReaderAction::CloseReader => "close-reader",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ReaderAction::NextPage => "Next page / slide",
            ReaderAction::PrevPage => "Previous page / slide",
            ReaderAction::ChapterStart => "Start of chapter",
            ReaderAction::ChapterEnd => "End of chapter",
            ReaderAction::Search => "Search in book",
            ReaderAction::PauseTiming => "Pause or resume timer",
            ReaderAction::ToggleTts => "Read aloud: pause / resume",
            ReaderAction::NextSentence => "Read aloud: next sentence",
            ReaderAction::PrevSentence => "Read aloud: previous sentence",
            ReaderAction::RestartSentence => "Read aloud: restart sentence",
            ReaderAction::MarkKnown => "Popup: mark word known",
            ReaderAction::ForceName => "Popup: add word as a name",
            ReaderAction::PopupScrollDown => "Popup: scroll down",
            ReaderAction::PopupScrollUp => "Popup: scroll up",
            ReaderAction::VnBacklog => "Visual novel: backlog",
            ReaderAction::VnHideCard => "Visual novel: hide / show card",
            ReaderAction::VnTranslate => "Visual novel: translate / reveal",
            ReaderAction::VnReplay => "Visual novel: replay audio",
            ReaderAction::ToggleSettings => "Appearance menu (Aa)",
            ReaderAction::ToggleStats => "Statistics panel",
            ReaderAction::CloseReader => "Close reader",
        }
    }

    pub fn hover(self) -> Option<&'static str> {
        Some(match self {
            ReaderAction::NextPage => {
                "In vertical mode, default ← and → swap automatically to match reading direction. \
                 In Visual novel mode, Enter also advances unless bound elsewhere."
            }
            ReaderAction::PrevPage => {
                "In vertical mode, default ← and → swap automatically to match reading direction."
            }
            ReaderAction::MarkKnown
            | ReaderAction::ForceName
            | ReaderAction::PopupScrollDown
            | ReaderAction::PopupScrollUp => "Active while the dictionary popup is open.",
            ReaderAction::ToggleTts
            | ReaderAction::NextSentence
            | ReaderAction::PrevSentence
            | ReaderAction::RestartSentence => "Active while read aloud is playing or paused.",
            ReaderAction::CloseReader => {
                "Esc always closes open popups, menus, selection, or search first."
            }
            _ => return None,
        })
    }

    /// Actions that only fire when the dictionary popup is open have their own
    /// conflict scope (so default ↑ / ↓ can scroll the popup without conflicting
    /// with page turning).
    fn popup_scope(self) -> bool {
        matches!(
            self,
            ReaderAction::MarkKnown
                | ReaderAction::ForceName
                | ReaderAction::PopupScrollDown
                | ReaderAction::PopupScrollUp
        )
    }

    fn default_keys(self) -> Vec<KeyboardShortcut> {
        let none = Modifiers::NONE;
        let ctrl = Modifiers::COMMAND;
        let shift = Modifiers::SHIFT;
        let k = |m, key| KeyboardShortcut::new(m, key);
        match self {
            ReaderAction::NextPage => vec![
                k(none, Key::ArrowRight),
                k(none, Key::ArrowDown),
                k(none, Key::PageDown),
                k(none, Key::Space),
            ],
            ReaderAction::PrevPage => vec![
                k(none, Key::ArrowLeft),
                k(none, Key::ArrowUp),
                k(none, Key::PageUp),
                k(none, Key::Backspace),
                k(shift, Key::Space),
            ],
            ReaderAction::ChapterStart => vec![k(none, Key::Home)],
            ReaderAction::ChapterEnd => vec![k(none, Key::End)],
            ReaderAction::Search => vec![k(ctrl, Key::F)],
            ReaderAction::PauseTiming => vec![k(none, Key::P)],
            ReaderAction::ToggleTts => vec![k(none, Key::K)],
            ReaderAction::NextSentence => vec![k(ctrl, Key::ArrowRight)],
            ReaderAction::PrevSentence => vec![k(ctrl, Key::ArrowLeft)],
            ReaderAction::RestartSentence => vec![k(ctrl, Key::ArrowUp)],
            ReaderAction::MarkKnown => vec![k(none, Key::A)],
            ReaderAction::ForceName => vec![k(none, Key::N)],
            ReaderAction::PopupScrollDown => vec![k(none, Key::ArrowDown)],
            ReaderAction::PopupScrollUp => vec![k(none, Key::ArrowUp)],
            ReaderAction::VnBacklog => vec![k(none, Key::L)],
            ReaderAction::VnHideCard => vec![k(none, Key::H)],
            ReaderAction::VnTranslate => vec![k(none, Key::T)],
            ReaderAction::VnReplay => vec![k(none, Key::R)],
            ReaderAction::ToggleSettings => vec![],
            ReaderAction::ToggleStats => vec![],
            ReaderAction::CloseReader => vec![k(none, Key::Escape)],
        }
    }

    fn index(self) -> usize {
        ReaderAction::ALL.iter().position(|&a| a == self).unwrap()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReaderShortcuts {
    keys: [Vec<KeyboardShortcut>; RN],
}

impl Default for ReaderShortcuts {
    fn default() -> Self {
        ReaderShortcuts {
            keys: ReaderAction::ALL.map(ReaderAction::default_keys),
        }
    }
}

impl ReaderShortcuts {
    pub fn from_saved(saved: &BTreeMap<String, Vec<String>>) -> Self {
        let mut s = ReaderShortcuts::default();
        for a in ReaderAction::ALL {
            if let Some(list) = saved.get(a.id()) {
                let mut parsed = Vec::new();
                for entry in list {
                    if let Some(k) = parse(entry)
                        && !parsed.contains(&k)
                    {
                        parsed.push(k);
                    }
                }
                s.keys[a.index()] = parsed;
            }
        }
        // Resolve duplicate keys within the same scope: explicitly saved wins over default.
        let chosen = |a: ReaderAction| saved.contains_key(a.id());
        for i in 0..RN {
            let a = ReaderAction::ALL[i];
            for j in i + 1..RN {
                let b = ReaderAction::ALL[j];
                if a.popup_scope() != b.popup_scope() {
                    continue;
                }
                let shared: Vec<KeyboardShortcut> = s.keys[i]
                    .iter()
                    .copied()
                    .filter(|k| s.keys[j].contains(k))
                    .collect();
                for k in shared {
                    if chosen(b) && !chosen(a) {
                        s.keys[i].retain(|x| *x != k);
                    } else {
                        s.keys[j].retain(|x| *x != k);
                    }
                }
            }
        }
        s
    }

    pub fn to_saved(&self) -> BTreeMap<String, Vec<String>> {
        ReaderAction::ALL
            .into_iter()
            .filter(|&a| !self.is_default(a))
            .map(|a| {
                (
                    a.id().to_owned(),
                    self.get(a).iter().copied().map(format).collect(),
                )
            })
            .collect()
    }

    pub fn get(&self, a: ReaderAction) -> &[KeyboardShortcut] {
        &self.keys[a.index()]
    }

    pub fn is_default(&self, a: ReaderAction) -> bool {
        self.keys[a.index()] == a.default_keys()
    }

    fn steal(&mut self, for_action: ReaderAction, k: KeyboardShortcut) -> Option<ReaderAction> {
        let scope = for_action.popup_scope();
        for b in ReaderAction::ALL {
            if b != for_action && b.popup_scope() == scope {
                let list = &mut self.keys[b.index()];
                let before = list.len();
                list.retain(|x| *x != k);
                if list.len() != before {
                    return Some(b);
                }
            }
        }
        None
    }

    /// Add `k` to `a`, stealing it from any conflicting action in the same scope.
    pub fn add(&mut self, a: ReaderAction, k: KeyboardShortcut) -> Option<ReaderAction> {
        let taken = self.steal(a, k);
        let list = &mut self.keys[a.index()];
        if !list.contains(&k) {
            list.push(k);
        }
        taken
    }

    /// Replace binding `idx` of `a` with `k`, stealing from any conflicting action.
    pub fn replace(
        &mut self,
        a: ReaderAction,
        idx: usize,
        k: KeyboardShortcut,
    ) -> Option<ReaderAction> {
        let taken = self.steal(a, k);
        let list = &mut self.keys[a.index()];
        if idx < list.len() {
            list[idx] = k;
            // Deduplicate while keeping order.
            let mut seen = Vec::with_capacity(list.len());
            list.retain(|x| {
                if seen.contains(x) {
                    false
                } else {
                    seen.push(*x);
                    true
                }
            });
        } else if !list.contains(&k) {
            list.push(k);
        }
        taken
    }

    pub fn remove_at(&mut self, a: ReaderAction, idx: usize) {
        let list = &mut self.keys[a.index()];
        if idx < list.len() {
            list.remove(idx);
        }
    }

    pub fn clear(&mut self, a: ReaderAction) {
        self.keys[a.index()].clear();
    }

    pub fn reset(&mut self, a: ReaderAction) -> Vec<ReaderAction> {
        let defaults = a.default_keys();
        let mut taken = Vec::new();
        for &k in &defaults {
            if let Some(b) = self.steal(a, k)
                && !taken.contains(&b)
            {
                taken.push(b);
            }
        }
        self.keys[a.index()] = defaults;
        taken
    }

    /// First key combo for `a`, formatted for tooltips and button labels.
    pub fn text(&self, ctx: &egui::Context, a: ReaderAction) -> Option<String> {
        self.get(a).first().copied().map(|k| display(ctx, k))
    }

    /// `text` with " (keys)" after it, for a button's hover text.
    pub fn hint(&self, ctx: &egui::Context, a: ReaderAction, text: &str) -> String {
        match self.text(ctx, a) {
            Some(k) => format!("{text} ({k})"),
            None => text.to_owned(),
        }
    }

    /// Take a press of any key bound to `a` this frame.
    pub fn consume(&self, ctx: &egui::Context, a: ReaderAction) -> bool {
        let keys = self.get(a);
        if keys.is_empty() {
            return false;
        }
        ctx.input_mut(|i| {
            let mut hit = false;
            for &k in keys {
                hit |= consume(i, k);
            }
            hit
        })
    }

    /// Prefer the non-directional defaults because vertical reading swaps the arrows.
    pub fn page_hint(&self, ctx: &egui::Context, next: bool) -> String {
        let (action, label, key) = if next {
            (ReaderAction::NextPage, "Next", Key::Space)
        } else {
            (ReaderAction::PrevPage, "Previous", Key::Backspace)
        };
        let preferred = KeyboardShortcut::new(Modifiers::NONE, key);
        if self.get(action).contains(&preferred) {
            format!("{label} ({})", display(ctx, preferred))
        } else {
            self.hint(ctx, action, label)
        }
    }

    /// Whether any non-popup reader action has bound `k`.
    fn has_reader_binding(&self, k: KeyboardShortcut) -> bool {
        ReaderAction::ALL
            .into_iter()
            .filter(|a| !a.popup_scope())
            .any(|a| self.get(a).contains(&k))
    }

    /// Consume page/slide forward & backward keys, swapping default ←/→ in vertical
    /// mode and accepting Enter in VN mode when Enter is not bound elsewhere.
    pub fn consume_page_turn(
        &self,
        ctx: &egui::Context,
        vertical: bool,
        is_vn: bool,
    ) -> (bool, bool) {
        let swap_lr = vertical
            && self.is_default(ReaderAction::NextPage)
            && self.is_default(ReaderAction::PrevPage);
        let map_key = |k: KeyboardShortcut| -> KeyboardShortcut {
            if swap_lr && k.modifiers.is_none() {
                match k.logical_key {
                    Key::ArrowRight => KeyboardShortcut::new(Modifiers::NONE, Key::ArrowLeft),
                    Key::ArrowLeft => KeyboardShortcut::new(Modifiers::NONE, Key::ArrowRight),
                    _ => k,
                }
            } else {
                k
            }
        };
        let enter_vn =
            is_vn && !self.has_reader_binding(KeyboardShortcut::new(Modifiers::NONE, Key::Enter));
        ctx.input_mut(|i| {
            let mut fwd = false;
            for &k in self.get(ReaderAction::NextPage) {
                fwd |= consume(i, map_key(k));
            }
            if enter_vn {
                fwd |= consume(i, KeyboardShortcut::new(Modifiers::NONE, Key::Enter));
            }
            let mut back = false;
            for &k in self.get(ReaderAction::PrevPage) {
                back |= consume(i, map_key(k));
            }
            (fwd, back)
        })
    }
}

/// Why these keys can't be a shortcut, if they can't.
fn reserved(k: KeyboardShortcut) -> Option<&'static str> {
    let m = k.modifiers;
    let ctrl_only = m.command && !m.ctrl && !m.alt;
    let plain = m.is_none();
    match k.logical_key {
        Key::Tab if plain || m == Modifiers::SHIFT => Some("moves between buttons and boxes."),
        Key::A | Key::Z | Key::Y if ctrl_only => Some("edits text in a text box."),
        Key::ArrowUp
        | Key::ArrowDown
        | Key::ArrowLeft
        | Key::ArrowRight
        | Key::Home
        | Key::End
        | Key::PageUp
        | Key::PageDown
            if plain =>
        {
            Some("moves through the Words tab and text boxes.")
        }
        Key::Enter | Key::Space | Key::Backspace | Key::Delete if plain => {
            Some("presses buttons or edits text.")
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_round_trip() {
        let mut s = Shortcuts::default();
        let ck = KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::K);
        // Taken from Anki, which had it.
        assert_eq!(s.set(Action::Library, Some(ck)), Some(Action::Anki));
        s.set(Action::Open, None);
        let saved = s.to_saved();
        assert_eq!(
            saved.get("library").map(String::as_str),
            Some("Ctrl+Shift+K")
        );
        assert_eq!(saved.get("anki").map(String::as_str), Some(""));
        assert_eq!(saved.get("open").map(String::as_str), Some(""));
        assert_eq!(saved.len(), 3);
        let back = Shortcuts::from_saved(&saved);
        for a in Action::ALL {
            assert_eq!(back.get(a), s.get(a), "{a:?}");
        }
    }

    #[test]
    fn parse_keys() {
        for k in Action::ALL.map(|a| a.default_keys().unwrap()) {
            assert_eq!(parse(&format(k)), Some(k));
        }
        let plus = KeyboardShortcut::new(Modifiers::COMMAND, Key::Plus);
        assert_eq!(parse(&format(plus)), Some(plus));
        assert_eq!(
            parse("Ctrl+Comma"),
            Some(KeyboardShortcut::new(Modifiers::COMMAND, Key::Comma))
        );
        assert_eq!(parse("Hyper+K"), None);
        assert_eq!(parse("Ctrl+NoSuchKey"), None);
    }

    #[test]
    fn chosen_keys_win_over_a_default() {
        let saved = BTreeMap::from([("anki".to_owned(), "Ctrl+O".to_owned())]);
        let s = Shortcuts::from_saved(&saved);
        assert_eq!(s.get(Action::Anki), Action::Open.default_keys());
        assert_eq!(s.get(Action::Open), None);
        // Both chosen: the first keeps them.
        let saved = BTreeMap::from([
            ("anki".to_owned(), "Ctrl+J".to_owned()),
            ("settings".to_owned(), "Ctrl+J".to_owned()),
        ]);
        let s = Shortcuts::from_saved(&saved);
        assert_eq!(s.get(Action::Anki), parse("Ctrl+J"));
        assert_eq!(s.get(Action::Settings), None);
    }

    #[test]
    fn exact_modifiers() {
        let k = KeyboardShortcut::new(Modifiers::COMMAND, Key::K);
        let press = |m| Event::Key {
            key: Key::K,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: m,
        };
        let windows_ctrl = Modifiers {
            ctrl: true,
            command: true,
            ..Modifiers::NONE
        };
        let mut i = egui::InputState::default();
        i.events = vec![press(windows_ctrl | Modifiers::SHIFT)];
        assert!(!consume(&mut i, k));
        i.events = vec![press(windows_ctrl)];
        assert!(consume(&mut i, k));
        assert!(i.events.is_empty());
        assert_eq!(pattern(windows_ctrl), Modifiers::COMMAND);
    }

    #[test]
    fn capture_skips_modifiers_pressed_alone() {
        let windows_ctrl = Modifiers {
            ctrl: true,
            command: true,
            ..Modifiers::NONE
        };
        let key = |key, pressed, repeat| Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat,
            modifiers: windows_ctrl,
        };
        // A fresh context for each: egui counts a key not let go as repeating.
        let frame = |ctx: &egui::Context, events: Vec<Event>, reader: bool| {
            let mut got = Captured::Waiting;
            let mut out = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    got = if reader {
                        capture_reader(ui.ctx())
                    } else {
                        capture(ui.ctx())
                    };
                },
            );
            out.textures_delta.clear();
            got
        };
        let ctrl_f = KeyboardShortcut::new(Modifiers::COMMAND, Key::F);
        for reader in [false, true] {
            let ctx = egui::Context::default();
            // As from winit: Ctrl goes down (and repeats) before F.
            assert!(matches!(
                frame(&ctx, vec![key(Key::ControlLeft, true, false)], reader),
                Captured::Waiting
            ));
            assert!(matches!(
                frame(&ctx, vec![key(Key::ControlLeft, true, true)], reader),
                Captured::Waiting
            ));
            assert!(
                matches!(frame(&ctx, vec![key(Key::F, true, false)], reader), Captured::Keys(k) if k == ctrl_f),
                "Ctrl then F is Ctrl+F (reader: {reader})"
            );
        }
    }

    #[test]
    fn reader_hints_follow_reassignments_and_unbound_actions() {
        // Both display paths on every runner: a Mac's goes through egui's
        // format_shortcut, which needs the fonts one frame loads.
        for os in [
            egui::os::OperatingSystem::Windows,
            egui::os::OperatingSystem::Mac,
        ] {
            let ctx = egui::Context::default();
            ctx.set_os(os);
            ctx.run_ui(Default::default(), |_| {})
                .textures_delta
                .clear();
            reader_hints_on(&ctx);
        }
    }

    fn reader_hints_on(ctx: &egui::Context) {
        let mut keys = ReaderShortcuts::default();
        let key = KeyboardShortcut::new(Modifiers::NONE, Key::J);
        for action in [
            ReaderAction::NextPage,
            ReaderAction::PrevPage,
            ReaderAction::MarkKnown,
            ReaderAction::ToggleTts,
            ReaderAction::PauseTiming,
            ReaderAction::VnReplay,
        ] {
            keys.clear(action);
            assert_eq!(keys.hint(ctx, action, "Action"), "Action");
            keys.add(action, key);
            assert_eq!(keys.hint(ctx, action, "Action"), "Action (J)");
            if matches!(action, ReaderAction::NextPage | ReaderAction::PrevPage) {
                let next = action == ReaderAction::NextPage;
                assert!(keys.page_hint(ctx, next).ends_with("(J)"));
                keys.clear(action);
                assert_eq!(
                    keys.page_hint(ctx, next),
                    if next { "Next" } else { "Previous" }
                );
            }
        }
    }

    #[test]
    fn reader_shortcuts_round_trip_and_conflict_scopes() {
        let mut rs = ReaderShortcuts::default();
        let j = KeyboardShortcut::new(Modifiers::NONE, Key::J);
        let p = KeyboardShortcut::new(Modifiers::NONE, Key::P);
        // Adding P to NextPage steals it from PauseTiming (same reader scope).
        assert_eq!(
            rs.add(ReaderAction::NextPage, p),
            Some(ReaderAction::PauseTiming)
        );
        assert!(rs.get(ReaderAction::PauseTiming).is_empty());
        // Adding J to NextPage adds cleanly without stealing.
        assert_eq!(rs.add(ReaderAction::NextPage, j), None);
        // PopupScrollDown uses ArrowDown (popup scope), which doesn't steal from NextPage.
        let down = KeyboardShortcut::new(Modifiers::NONE, Key::ArrowDown);
        assert!(rs.get(ReaderAction::NextPage).contains(&down));
        assert!(rs.get(ReaderAction::PopupScrollDown).contains(&down));
        assert_eq!(
            rs.replace(ReaderAction::MarkKnown, 0, down),
            Some(ReaderAction::PopupScrollDown)
        );
        assert!(rs.get(ReaderAction::NextPage).contains(&down));

        let saved = rs.to_saved();
        let back = ReaderShortcuts::from_saved(&saved);
        for a in ReaderAction::ALL {
            assert_eq!(back.get(a), rs.get(a), "{a:?}");
        }
    }
}
