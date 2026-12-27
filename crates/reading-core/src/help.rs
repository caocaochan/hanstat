//! Offline control reference. Each section is a location, not an icon namespace.
//! Format: @topic icon|rail section|title, #group, then
//! [D: or A:]icon(s) or - for a text button|label|effect|detail|aliases|shortcut ID.
//! Trailing fields are optional. Never embed executable commands in the guide.
use std::sync::OnceLock;

#[derive(Debug)]
pub struct Control {
    pub topic: &'static str,
    pub section: &'static str,
    pub category: &'static str,
    pub group: &'static str,
    pub icons: &'static str,
    pub label: &'static str,
    pub effect: &'static str,
    pub detail: &'static str,
    pub shortcut: &'static str,
    pub search: String,
    aliases: String,
}

/// Rank direct matches above incidental mentions, preserving UI order within each rank.
pub fn search(android: bool, query: &str, binding: impl Fn(&str) -> String) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return Vec::new();
    }
    let words = query.split_whitespace().collect::<Vec<_>>();
    let mut hits = Vec::new();
    for (i, c) in controls(android).iter().enumerate() {
        let key = if c.shortcut.is_empty() {
            String::new()
        } else {
            binding(c.shortcut).to_lowercase()
        };
        if !words
            .iter()
            .all(|w| c.search.contains(w) || key.contains(w))
        {
            continue;
        }
        let label = c.label.to_lowercase();
        let rank = if query == key || label == query {
            0
        } else if label.starts_with(&query) || c.icons.split_whitespace().any(|s| s == query) {
            1
        } else if label.contains(&query) || c.aliases.contains(&query) {
            2
        } else {
            3
        };
        hits.push((rank, i));
    }
    hits.sort_unstable();
    hits.into_iter().map(|(_, i)| i).collect()
}

pub fn controls(android: bool) -> &'static [Control] {
    static DESKTOP: OnceLock<Vec<Control>> = OnceLock::new();
    static ANDROID: OnceLock<Vec<Control>> = OnceLock::new();
    (if android { &ANDROID } else { &DESKTOP }).get_or_init(|| parse(android))
}

fn parse(android: bool) -> Vec<Control> {
    let mut out = Vec::new();
    let mut topic = ["", "", ""];
    let mut group = "";
    for line in include_str!("help.txt").lines().filter(|s| !s.is_empty()) {
        if let Some(name) = line.strip_prefix('@') {
            topic = name
                .split('|')
                .collect::<Vec<_>>()
                .try_into()
                .expect("help category");
            group = "";
            continue;
        }
        if let Some(name) = line.strip_prefix('#') {
            group = name;
            continue;
        }
        if line.starts_with(if android { "D:" } else { "A:" }) {
            continue;
        }
        let line = line
            .strip_prefix(if android { "A:" } else { "D:" })
            .unwrap_or(line);
        let mut fields = line.split('|');
        let icons = fields.next().unwrap();
        let label = fields.next().expect("control label");
        let effect = fields.next().expect("control purpose");
        let detail = fields.next().unwrap_or_default();
        let aliases = fields.next().unwrap_or_default();
        let shortcut = fields.next().unwrap_or_default();
        assert!(
            fields.next().is_none() && !group.is_empty(),
            "bad control: {line}"
        );
        let [key, section, category] = topic;
        let search = format!("{category} {group} {icons} {label} {effect} {detail} {aliases}")
            .to_lowercase();
        out.push(Control {
            topic: key,
            section,
            category,
            group,
            icons,
            label,
            effect,
            detail,
            shortcut,
            aliases: aliases.to_lowercase(),
            search,
        });
    }
    out
}
