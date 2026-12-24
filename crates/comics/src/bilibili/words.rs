//! What 夜读 says about the site's states, on every platform the same (§8.6).

use super::{Comic, Gate, Problem, Reading, Row, Shows, chapter_label};

/// The picture beside a message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Person,
    Lock,
    Region,
    Warning,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Told {
    pub mark: Mark,
    pub title: &'static str,
    pub why: String,
    pub sign_in: bool,
    /// Trying again may help.
    pub again: bool,
}

impl Told {
    fn new(mark: Mark, title: &'static str, why: impl Into<String>) -> Self {
        Self {
            mark,
            title,
            why: why.into(),
            sign_in: false,
            again: false,
        }
    }
}

impl Gate {
    /// `what`: chapter or comic.
    pub fn told(&self, what: &str) -> Told {
        match self {
            Gate::SignIn => Told {
                sign_in: true,
                ..Told::new(
                    Mark::Lock,
                    "Sign in to read this chapter",
                    "This chapter is locked on Bilibili. Sign in to see how to open it.",
                )
            },
            Gate::Locked => Told::new(Mark::Lock, "Locked on Bilibili", ""),
            Gate::Region(_) => Told::new(
                Mark::Region,
                "Not available in your region",
                format!(
                    "Bilibili doesn’t offer this {what} where you are. Your place and history are kept."
                ),
            ),
            Gate::Removed(_) => Told::new(
                Mark::Warning,
                "No longer on Bilibili",
                format!(
                    "This {what} was taken down or never existed. Your reading history is kept."
                ),
            ),
            Gate::Unknown(said) => Told {
                again: true,
                ..Told::new(
                    Mark::Warning,
                    "Bilibili doesn’t show this",
                    if said.is_empty() {
                        format!("The {what} did not load, and the site did not say why.")
                    } else {
                        said.clone()
                    },
                )
            },
        }
    }
}

impl Problem {
    pub fn told(&self) -> Told {
        match self {
            Problem::SignIn => Told {
                sign_in: true,
                ..Told::new(
                    Mark::Person,
                    "Sign in to see your shelf",
                    "The comics you follow on Bilibili appear here.",
                )
            },
            Problem::NoAnswer(why) => Told {
                again: true,
                ..Told::new(Mark::Warning, "Bilibili can’t be reached", why.clone())
            },
            Problem::Changed => Told {
                again: true,
                ..Told::new(
                    Mark::Warning,
                    "Bilibili has changed this page",
                    "夜读 can’t show it in its own design until it is updated. The original page works, with word lookup.",
                )
            },
            Problem::Said(gate) => gate.told("comic"),
        }
    }
}

impl Reading {
    /// `Bilibili · chapter 12`
    pub fn place_name(&self) -> String {
        let label = chapter_label(&self.number().0);
        match label.strip_prefix("Ch. ") {
            Some(n) => format!("Bilibili · chapter {n}"),
            None if label.is_empty() => "Bilibili".to_owned(),
            None => format!("Bilibili · {label}"),
        }
    }

    /// `End of chapter 12`
    pub fn end_name(&self) -> String {
        let label = chapter_label(&self.number().0).replace("Ch. ", "chapter ");
        match label.is_empty() {
            true => "End of the chapter".to_owned(),
            false => format!("End of {label}"),
        }
    }
}

impl Comic {
    /// `Completed · 208 chapters` or `Updating · 30 chapters`
    pub fn state(&self) -> String {
        let note = &self.card.note;
        if note.starts_with("Completed") {
            return note.clone();
        }
        match self.chapters.len() {
            1 => "Updating · 1 chapter".to_owned(),
            n => format!("Updating · {n} chapters"),
        }
    }
}

impl Row {
    /// `2` of chapter 002, for a narrow column.
    pub fn number(&self) -> String {
        let label = chapter_label(&self.chapter.number);
        label.trim_start_matches("Ch. ").to_owned()
    }

    /// `Continue · chapter 12`
    pub fn button(&self, begun: bool) -> String {
        let label = chapter_label(&self.chapter.number).replace("Ch. ", "chapter ");
        let what = if begun { "Continue" } else { "Read" };
        match label.is_empty() {
            true => what.to_owned(),
            false => format!("{what} · {label}"),
        }
    }

    /// Whether it is meant by what the user typed: the beginning of its number
    /// or a part of its name.
    pub fn is_found(&self, typed: &str) -> bool {
        let typed = typed.trim().to_lowercase();
        let number = &self.chapter.number;
        number.starts_with(&typed)
            || number.trim_start_matches('0').starts_with(&typed)
            || self.chapter.name.to_lowercase().contains(&typed)
    }
}

impl Shows {
    /// The ranking behind the nth country of *Popular*.
    pub fn popular_ranking(&self, n: usize) -> &'static str {
        let Shows::Home { popular, .. } = self else {
            return "0";
        };
        match popular.get(n).map(|g| g.name.as_str()) {
            Some("China") => "1",
            Some("Korea") => "2",
            _ => "0",
        }
    }
}
