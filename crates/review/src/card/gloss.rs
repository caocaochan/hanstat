//! Definitions that Yomitan put on a card, as the lines the popup shows.
//! Its HTML is what a dictionary's own data was turned into, so it can be
//! turned back.

use ego_tree::NodeRef;
use hanstat_dict::gloss::{GlossLine, GlossSpan, Sheet, gloss_lines};
use scraper::Node;
use serde_json::{Map, Value, json};

const DEEP: usize = 150;

fn attr<'a>(n: &NodeRef<'a, Node>, name: &str) -> Option<&'a str> {
    n.value().as_element()?.attr(name)
}

fn name<'a>(n: &NodeRef<'a, Node>) -> &'a str {
    n.value().as_element().map_or("", |e| e.name())
}

fn has_class(n: &NodeRef<Node>, class: &str) -> bool {
    n.value()
        .as_element()
        .is_some_and(|e| e.classes().any(|c| c == class))
}

/// The dictionary an entry is from.
fn of(n: &NodeRef<Node>) -> Option<String> {
    let name = attr(n, "data-dictionary").or_else(|| attr(n, "data-details"))?;
    Some(name.trim().into())
}

/// Whether definitions begin here.
pub(super) fn is(n: NodeRef<Node>) -> bool {
    has_class(&n, "yomitan-glossary")
        || (matches!(name(&n), "ol" | "ul") && n.children().any(|c| of(&c).is_some()))
}

/// Each dictionary with its lines.
pub(super) fn read(n: NodeRef<Node>) -> Vec<(String, Vec<GlossLine>)> {
    let mut entries = vec![];
    find(n, &mut entries, 0);
    if entries.is_empty() {
        entries.push(n);
    }
    let css: String = n
        .descendants()
        .filter(|d| name(d) == "style")
        .flat_map(|s| s.children().filter_map(|t| t.value().as_text()))
        .fold(String::new(), |all, t| all + t + "\n");
    let mut out: Vec<(String, Vec<GlossLine>)> = vec![];
    for e in entries {
        let title = of(&e).unwrap_or_default();
        let (mut content, mut tags) = (vec![], String::new());
        for c in e.children() {
            // "(n, uk, JMdict)", or a list of tags.
            let head = name(&c) == "i" || has_class(&c, "dict-group__tag-list");
            if head && content.iter().all(|v| v == " ") {
                tags = labels(&c, &title);
            } else {
                content.extend(value(c, 0));
            }
        }
        let sheet = (!css.is_empty()).then(|| Sheet::parse(&own(&css, &title)));
        let item = json!([{"type": "structured-content", "content": content}]);
        let mut lines = gloss_lines(item.to_string().as_bytes(), sheet.as_ref());
        if !tags.is_empty() {
            lines.insert(
                0,
                GlossLine {
                    spans: vec![GlossSpan {
                        text: tags,
                        muted: true,
                        small: true,
                        ..GlossSpan::default()
                    }],
                    ..GlossLine::default()
                },
            );
        }
        if lines.is_empty() {
            continue;
        }
        match out.last_mut() {
            Some(last) if last.0 == title => last.1.extend(lines),
            _ => out.push((title, lines)),
        }
    }
    out
}

fn find<'a>(n: NodeRef<'a, Node>, out: &mut Vec<NodeRef<'a, Node>>, deep: usize) {
    if deep > DEEP {
        return;
    }
    for c in n.children() {
        if of(&c).is_some() && name(&c) != "style" {
            out.push(c);
        } else {
            find(c, out, deep + 1);
        }
    }
}

/// What stands before a definition beside the dictionary's name.
fn labels(n: &NodeRef<Node>, title: &str) -> String {
    let all = if name(n) == "i" {
        let text = text(*n);
        let inner = text.trim().trim_start_matches('(').trim_end_matches(')');
        inner.split(", ").map(str::to_owned).collect::<Vec<_>>()
    } else {
        n.children().map(text).collect()
    };
    let mut out: Vec<&str> = all.iter().map(|s| s.trim()).collect();
    out.retain(|s| !s.is_empty() && *s != title && !title.starts_with(&format!("{s} [")));
    out.join(" · ")
}

fn text(n: NodeRef<Node>) -> String {
    let texts = n.descendants().filter_map(|d| d.value().as_text());
    texts.fold(String::new(), |all, t| all + t)
}

/// The rules of one dictionary without what says that they are its own.
fn own(css: &str, title: &str) -> String {
    css.replace(".yomitan-glossary ", "")
        .replace(&format!("[data-dictionary=\"{title}\"] "), "")
}

fn camel(s: &str) -> String {
    let mut out = String::new();
    let mut up = false;
    for c in s.trim_start_matches('-').chars() {
        if c == '-' {
            up = true;
        } else {
            out.extend(up.then(|| c.to_ascii_uppercase()).or(Some(c)));
            up = false;
        }
    }
    out
}

fn value(n: NodeRef<Node>, deep: usize) -> Option<Value> {
    match n.value() {
        Node::Text(t) => {
            let blank = t.chars().all(|c| c.is_ascii_whitespace());
            // Line breaks of the page itself mean nothing.
            Some(if blank {
                (!t.contains('\n')).then(|| " ".into())?
            } else {
                t.replace('\n', " ").into()
            })
        }
        Node::Element(e) => {
            let tag = e.name();
            let media = e.attr("href").unwrap_or_default();
            if matches!(tag, "style" | "script") || media.starts_with("yomitan_dictionary_media") {
                return None;
            }
            if deep > DEEP {
                return None;
            }
            let mut o = Map::new();
            o.insert("tag".into(), tag.into());
            let (mut data, mut style) = (Map::new(), Map::new());
            for (k, v) in e.attrs() {
                if let Some(k) = k.strip_prefix("data-sc-") {
                    data.insert(camel(k), v.into());
                } else if matches!(k, "href" | "title" | "lang" | "open") {
                    let v = if k == "open" { true.into() } else { v.into() };
                    o.insert(k.into(), v);
                }
            }
            for d in e.attr("style").unwrap_or_default().split(';') {
                if let Some((k, v)) = d.split_once(':') {
                    style.insert(camel(k.trim()), v.trim().into());
                }
            }
            for (k, v) in [("data", data), ("style", style)] {
                if !v.is_empty() {
                    o.insert(k.into(), v.into());
                }
            }
            let content: Vec<Value> = n.children().filter_map(|c| value(c, deep + 1)).collect();
            if !content.is_empty() {
                o.insert("content".into(), content.into());
            }
            Some(o.into())
        }
        _ => None,
    }
}
