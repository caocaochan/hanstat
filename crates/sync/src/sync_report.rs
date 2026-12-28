//! "Copy sync report": what is needed to find out why a sync doesn't work,
//! without names of books, people or devices.

use crate::lan::PeerSyncPrefs;
use crate::sync_choices::{CHOICES, State, on_parts};
use serde::Deserialize;

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Report {
    pub app: String,
    pub system: String,
    /// Such as `("Books", 12)`.
    pub counts: Vec<(String, u64)>,
    pub links: Vec<Link>,
    /// Titles in messages that may stay.
    pub dictionaries: Vec<String>,
}

/// Dropbox, or a device paired over Wi-Fi.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Link {
    /// Replaced by `alias` in messages.
    pub name: String,
    pub alias: String,
    /// The other device's version. Empty for Dropbox.
    pub app: String,
    pub wire: u32,
    pub auto: bool,
    pub prefs: PeerSyncPrefs,
    pub result: Option<LastResult>,
    /// What a currently running sync is doing, if any.
    pub active: String,
    /// Ephemeral connection error not recorded in `result` (e.g. unreachable).
    pub error: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct LastResult {
    /// Unix ms.
    pub at: u64,
    pub ok: bool,
    pub text: String,
    pub problems: Vec<String>,
    pub failures: u32,
    pub last_good: u64,
}

pub fn text(r: &Report, now_ms: u64) -> String {
    let mut out = format!("夜读 sync report\nVersion {} on {}\n", r.app, r.system);
    for (name, n) in &r.counts {
        out.push_str(&format!("{name}: {n}\n"));
    }
    if r.links.is_empty() {
        out.push_str("\nNothing is set up.\n");
    }
    let clean = |s: &str| {
        let mut s = s.to_owned();
        for l in r.links.iter().filter(|l| !l.name.trim().is_empty()) {
            s = s.replace(&l.name, &l.alias);
        }
        hide_titles(&s, &r.dictionaries)
    };
    for l in &r.links {
        out.push_str(&format!("\n{}\n", l.alias));
        if l.wire > 0 || !l.app.is_empty() {
            let app = if l.app.is_empty() { "unknown" } else { &l.app };
            out.push_str(&format!("Its version: {app}, messages v{}\n", l.wire));
        }
        out.push_str(if l.auto {
            "Automatic: on\n"
        } else {
            "Automatic: off\n"
        });
        let on = on_parts(l.prefs);
        for state in [State::On, State::Some, State::Off] {
            let names: Vec<_> = CHOICES
                .iter()
                .filter(|c| c.state(&on, &[]) == state)
                .map(|c| c.name)
                .collect();
            if !names.is_empty() {
                out.push_str(&format!("{state:?}: {}\n", names.join(", ")));
            }
        }
        if !l.active.is_empty() {
            out.push_str(&format!("Running now: {}\n", clean(&l.active)));
        }
        if !l.error.is_empty() {
            out.push_str(&format!("Current error: {}\n", clean(&l.error)));
        }
        let Some(last) = &l.result else {
            out.push_str("Never synced\n");
            continue;
        };
        out.push_str(&format!(
            "Last sync {} ago: {}{}\n",
            ago(now_ms.saturating_sub(last.at)),
            if last.ok { "" } else { "FAILED. " },
            clean(&last.text)
        ));
        if !last.ok {
            let good = match last.last_good {
                0 => "never".to_owned(),
                at => format!("{} ago", ago(now_ms.saturating_sub(at))),
            };
            out.push_str(&format!(
                "Failed in a row: {}, last good one: {good}\n",
                last.failures
            ));
        }
        for p in last.problems.iter().take(50) {
            out.push_str(&format!("- {}\n", clean(p)));
        }
        if last.problems.len() > 50 {
            out.push_str(&format!("- and {} more\n", last.problems.len() - 50));
        }
    }
    out
}

fn ago(ms: u64) -> String {
    match ms / 1000 {
        s @ 0..=119 => format!("{s} s"),
        s @ 120..=7199 => format!("{} min", s / 60),
        s @ 7200..=172_799 => format!("{} h", s / 3600),
        s => format!("{} days", s / 86_400),
    }
}

/// Messages quote titles as “title”.
fn hide_titles(s: &str, keep: &[String]) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(start) = rest.find('“') {
        let inner = start + '“'.len_utf8();
        let end = rest[inner..].find('”').map_or(rest.len(), |e| inner + e);
        out.push_str(&rest[..inner]);
        let title = &rest[inner..end];
        out.push_str(if keep.iter().any(|k| k == title) {
            title
        } else {
            "…"
        });
        rest = &rest[end..];
    }
    out + rest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_books_and_devices_out() {
        let r = Report {
            app: "2026.12.23.01".into(),
            system: "Android 16".into(),
            counts: vec![("Books".into(), 12)],
            dictionaries: vec!["CC-CEDICT".into()],
            links: vec![Link {
                name: "LEI-PC".into(),
                alias: "Computer 1".into(),
                app: "2026.12.22.01".into(),
                wire: 2,
                auto: true,
                result: Some(LastResult {
                    at: 1_000_000,
                    text: "Sync with LEI-PC stopped: no answer".into(),
                    problems: vec![
                        "“灯塔” is damaged.".into(),
                        "“CC-CEDICT” was left out: no space on LEI-PC.".into(),
                        "“灯塔".into(),
                    ],
                    failures: 3,
                    ..LastResult::default()
                }),
                active: "Syncing progress history with LEI-PC…".into(),
                error: "LEI-PC did not answer.".into(),
                ..Link::default()
            }],
        };
        let t = text(&r, 1_300_000);
        assert!(!t.contains("LEI") && !t.contains("灯塔"), "{t}");
        for part in [
            "Version 2026.12.23.01 on Android 16",
            "Books: 12",
            "Running now: Syncing progress history with Computer 1…",
            "Current error: Computer 1 did not answer.",
            "Last sync 5 min ago: FAILED. Sync with Computer 1 stopped: no answer",
            "Failed in a row: 3, last good one: never",
            "- “…” is damaged.",
            "- “CC-CEDICT” was left out: no space on Computer 1.",
            "Its version: 2026.12.22.01, messages v2",
        ] {
            assert!(t.contains(part), "{part}\n{t}");
        }
        assert!(
            t.lines()
                .any(|l| l.starts_with("Off: ") && l.contains("Dictionaries"))
        );
    }
}
