//! Game controller action bindings for Review study sessions.
//!
//! Defaults follow `docs/review-plan.md` §9 and `docs/review-mockups/controls.png`.
//! Stored inside `Rules` so remappings persist and sync cleanly.

use serde::{Deserialize, Serialize};

/// Actions a game controller can trigger while studying.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    ShowOrGood,
    Again,
    Hard,
    Good,
    Easy,
    Undo,
    PlayAudio,
    OpenInBook,
    EditCard,
    PauseCard,
    LookupWord,
}

impl Action {
    /// Rows shown in the "Controller and keys" modal (`controls.png`).
    pub const MODAL_ROWS: [Self; 8] = [
        Self::ShowOrGood,
        Self::Again,
        Self::Undo,
        Self::PlayAudio,
        Self::OpenInBook,
        Self::EditCard,
        Self::PauseCard,
        Self::LookupWord,
    ];

    /// Extra four-button D-pad bindings (shown when four answers are on).
    pub const FOUR_BUTTON_ROWS: [Self; 3] = [Self::Hard, Self::Good, Self::Easy];

    pub const fn label(self) -> &'static str {
        match self {
            Self::ShowOrGood => "Show answer · Good",
            Self::Again => "Again",
            Self::Hard => "Hard (four buttons)",
            Self::Good => "Good (four buttons)",
            Self::Easy => "Easy (four buttons)",
            Self::Undo => "Undo",
            Self::PlayAudio => "Play audio",
            Self::OpenInBook => "Open in book",
            Self::EditCard => "Edit card",
            Self::PauseCard => "Pause card",
            Self::LookupWord => "Look up a word",
        }
    }

    pub const fn key_hint(self) -> &'static str {
        match self {
            Self::ShowOrGood => "Space",
            Self::Again => "1",
            Self::Hard => "2",
            Self::Good => "3",
            Self::Easy => "4",
            Self::Undo => "Ctrl+Z",
            Self::PlayAudio => "R",
            Self::OpenInBook => "O",
            Self::EditCard => "E",
            Self::PauseCard => "P",
            Self::LookupWord => "hover",
        }
    }

    pub const fn key_id(self) -> Option<&'static str> {
        match self {
            Self::ShowOrGood => Some("review-answer"),
            Self::Again => Some("review-again"),
            Self::Hard => Some("review-hard"),
            Self::Good => Some("review-good"),
            Self::Easy => Some("review-easy"),
            Self::Undo => Some("review-undo"),
            Self::PlayAudio => Some("review-audio"),
            Self::OpenInBook => Some("review-book"),
            Self::EditCard => Some("review-edit"),
            Self::PauseCard => Some("review-pause"),
            Self::LookupWord => None,
        }
    }
}

/// Logical gamepad buttons, matching Xbox / standard layout labels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PadButton {
    A,
    B,
    X,
    Y,
    Lb,
    Rb,
    Menu,
    View,
    DpadLeft,
    DpadUp,
    DpadRight,
    DpadDown,
    LeftStick,
    RightStick,
}

impl PadButton {
    pub const fn label(self) -> &'static str {
        match self {
            Self::A => "A",
            Self::B => "B",
            Self::X => "X",
            Self::Y => "Y",
            Self::Lb => "LB",
            Self::Rb => "RB",
            Self::Menu => "Menu",
            Self::View => "View",
            Self::DpadLeft => "D-pad ←",
            Self::DpadUp => "D-pad ↑",
            Self::DpadRight => "D-pad →",
            Self::DpadDown => "D-pad ↓",
            Self::LeftStick => "Left stick",
            Self::RightStick => "Right stick",
        }
    }

    pub fn from_name(s: &str) -> Option<Self> {
        match s {
            "a" => Some(Self::A),
            "b" => Some(Self::B),
            "x" => Some(Self::X),
            "y" => Some(Self::Y),
            "lb" => Some(Self::Lb),
            "rb" => Some(Self::Rb),
            "menu" => Some(Self::Menu),
            "view" => Some(Self::View),
            "dpad_left" => Some(Self::DpadLeft),
            "dpad_up" => Some(Self::DpadUp),
            "dpad_right" => Some(Self::DpadRight),
            "dpad_down" => Some(Self::DpadDown),
            "left_stick" => Some(Self::LeftStick),
            "right_stick" => Some(Self::RightStick),
            _ => None,
        }
    }

    pub const fn as_name(self) -> &'static str {
        match self {
            Self::A => "a",
            Self::B => "b",
            Self::X => "x",
            Self::Y => "y",
            Self::Lb => "lb",
            Self::Rb => "rb",
            Self::Menu => "menu",
            Self::View => "view",
            Self::DpadLeft => "dpad_left",
            Self::DpadUp => "dpad_up",
            Self::DpadRight => "dpad_right",
            Self::DpadDown => "dpad_down",
            Self::LeftStick => "left_stick",
            Self::RightStick => "right_stick",
        }
    }
}

/// Configurable button mapping for Review study.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ControllerMap {
    pub show_or_good: PadButton,
    pub again: PadButton,
    pub hard: PadButton,
    pub good: PadButton,
    pub easy: PadButton,
    pub undo: PadButton,
    pub play_audio: PadButton,
    pub open_in_book: PadButton,
    pub edit_card: PadButton,
    pub pause_card: PadButton,
    pub lookup_word: PadButton,
}

impl Default for ControllerMap {
    fn default() -> Self {
        Self {
            show_or_good: PadButton::A,
            again: PadButton::B,
            hard: PadButton::DpadLeft,
            good: PadButton::DpadUp,
            easy: PadButton::DpadRight,
            undo: PadButton::X,
            play_audio: PadButton::Y,
            open_in_book: PadButton::Rb,
            edit_card: PadButton::Menu,
            pause_card: PadButton::Lb,
            lookup_word: PadButton::LeftStick,
        }
    }
}

impl ControllerMap {
    pub fn button_for(&self, action: Action) -> PadButton {
        match action {
            Action::ShowOrGood => self.show_or_good,
            Action::Again => self.again,
            Action::Hard => self.hard,
            Action::Good => self.good,
            Action::Easy => self.easy,
            Action::Undo => self.undo,
            Action::PlayAudio => self.play_audio,
            Action::OpenInBook => self.open_in_book,
            Action::EditCard => self.edit_card,
            Action::PauseCard => self.pause_card,
            Action::LookupWord => self.lookup_word,
        }
    }

    fn slot_mut(&mut self, action: Action) -> &mut PadButton {
        match action {
            Action::ShowOrGood => &mut self.show_or_good,
            Action::Again => &mut self.again,
            Action::Hard => &mut self.hard,
            Action::Good => &mut self.good,
            Action::Easy => &mut self.easy,
            Action::Undo => &mut self.undo,
            Action::PlayAudio => &mut self.play_audio,
            Action::OpenInBook => &mut self.open_in_book,
            Action::EditCard => &mut self.edit_card,
            Action::PauseCard => &mut self.pause_card,
            Action::LookupWord => &mut self.lookup_word,
        }
    }

    /// Rebinds `action` to `button`. If another action already used `button`,
    /// swaps them so no action becomes unreachable.
    pub fn bind(&mut self, action: Action, button: PadButton) {
        let old = self.button_for(action);
        if old == button {
            return;
        }
        let all = [
            Action::ShowOrGood,
            Action::Again,
            Action::Hard,
            Action::Good,
            Action::Easy,
            Action::Undo,
            Action::PlayAudio,
            Action::OpenInBook,
            Action::EditCard,
            Action::PauseCard,
            Action::LookupWord,
        ];
        for other in all {
            if other != action && self.button_for(other) == button {
                *self.slot_mut(other) = old;
                break;
            }
        }
        *self.slot_mut(action) = button;
    }

    /// Resolves which action a button press triggers in the current study state.
    pub fn resolve(&self, button: PadButton, answered: bool, four_buttons: bool) -> Option<Action> {
        if button == self.show_or_good {
            return Some(Action::ShowOrGood);
        }
        if answered {
            if button == self.again {
                return Some(Action::Again);
            }
            if four_buttons {
                if button == self.hard {
                    return Some(Action::Hard);
                }
                if button == self.good {
                    return Some(Action::Good);
                }
                if button == self.easy {
                    return Some(Action::Easy);
                }
            }
        }
        if button == self.undo {
            return Some(Action::Undo);
        }
        if button == self.play_audio {
            return Some(Action::PlayAudio);
        }
        if button == self.open_in_book {
            return Some(Action::OpenInBook);
        }
        if button == self.edit_card {
            return Some(Action::EditCard);
        }
        if button == self.pause_card {
            return Some(Action::PauseCard);
        }
        if button == self.lookup_word {
            return Some(Action::LookupWord);
        }
        None
    }

    /// Finds the modal row matching `button` (for live highlight when pressing a button).
    pub fn action_of(&self, button: PadButton) -> Option<Action> {
        Action::MODAL_ROWS
            .into_iter()
            .chain(Action::FOUR_BUTTON_ROWS)
            .find(|&a| self.button_for(a) == button)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_bindings_match_plan() {
        let map = ControllerMap::default();
        assert_eq!(
            map.resolve(PadButton::A, false, false),
            Some(Action::ShowOrGood)
        );
        assert_eq!(map.resolve(PadButton::B, false, false), None);
        assert_eq!(map.resolve(PadButton::B, true, false), Some(Action::Again));
        assert_eq!(map.resolve(PadButton::DpadLeft, true, false), None);
        assert_eq!(
            map.resolve(PadButton::DpadLeft, true, true),
            Some(Action::Hard)
        );
        assert_eq!(
            map.resolve(PadButton::DpadUp, true, true),
            Some(Action::Good)
        );
        assert_eq!(
            map.resolve(PadButton::DpadRight, true, true),
            Some(Action::Easy)
        );
        assert_eq!(map.resolve(PadButton::X, false, false), Some(Action::Undo));
        assert_eq!(
            map.resolve(PadButton::Y, false, false),
            Some(Action::PlayAudio)
        );
        assert_eq!(
            map.resolve(PadButton::Rb, false, false),
            Some(Action::OpenInBook)
        );
        assert_eq!(
            map.resolve(PadButton::Menu, false, false),
            Some(Action::EditCard)
        );
        assert_eq!(
            map.resolve(PadButton::Lb, false, false),
            Some(Action::PauseCard)
        );
        assert_eq!(
            map.resolve(PadButton::LeftStick, true, false),
            Some(Action::LookupWord)
        );
    }

    #[test]
    fn rebind_swaps_conflicting_buttons() {
        let mut map = ControllerMap::default();
        map.bind(Action::Again, PadButton::A);
        assert_eq!(map.button_for(Action::Again), PadButton::A);
        assert_eq!(map.button_for(Action::ShowOrGood), PadButton::B);
    }
}
