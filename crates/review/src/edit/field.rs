//! A field as text the user can edit, and back. A field is HTML, often that
//! of a dictionary: what the user doesn't touch keeps every tag it has, and
//! a changed word stays bold where it was.

use crate::search::{entity, tag};
use std::fmt::Write;

#[derive(Clone, Debug, PartialEq)]
enum What {
    /// As it is read.
    Text(String),
    Break,
    /// Begins or ends a block: the text after it is on a new line.
    Block,
    /// A picture or a sound, by its name.
    Medium(String),
    /// Anything that isn't seen.
    Tag,
}

#[derive(Clone, Debug)]
struct Piece {
    what: What,
    raw: String,
    /// The tag that ends or begins it.
    partner: Option<usize>,
}

const BLOCKS: [&str; 24] = [
    "address",
    "article",
    "blockquote",
    "center",
    "dd",
    "details",
    "div",
    "dl",
    "dt",
    "footer",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hr",
    "li",
    "ol",
    "p",
    "section",
    "table",
    "ul",
];
/// What is empty is left out when its text is gone.
const INLINE: [&str; 13] = [
    "a", "b", "em", "font", "i", "mark", "rt", "s", "small", "span", "strong", "sub", "u",
];

fn name(raw: &str) -> String {
    raw.trim_start_matches(['<', '/'])
        .chars()
        .take_while(char::is_ascii_alphanumeric)
        .flat_map(char::to_lowercase)
        .collect()
}

fn pieces(field: &str) -> Vec<Piece> {
    let mut out: Vec<Piece> = vec![];
    // Tags that are open: their name and place.
    let mut open: Vec<(String, usize)> = vec![];
    let text = |out: &mut Vec<Piece>, s: &str| {
        if s.is_empty() {
            return;
        }
        if let Some(Piece {
            what: What::Text(t),
            ..
        }) = out.last_mut()
        {
            t.push_str(s);
        } else {
            out.push(Piece {
                what: What::Text(s.into()),
                raw: String::new(),
                partner: None,
            });
        }
    };
    let mut rest = field;
    while let Some(at) = rest.find(['<', '&', '[']) {
        text(&mut out, &rest[..at].replace(['\n', '\r', '\t'], " "));
        rest = &rest[at..];
        if rest.starts_with('&') {
            let nbsp = rest.starts_with("&nbsp;");
            let (skip, put) = entity(rest);
            let c = if nbsp { Some('\u{a0}') } else { put };
            text(&mut out, &c.map(String::from).unwrap_or_default());
            rest = &rest[skip..];
            continue;
        }
        if rest.starts_with('[') {
            let end = rest.starts_with("[sound:").then(|| rest.find(']'));
            let Some(end) = end.flatten() else {
                text(&mut out, "[");
                rest = &rest[1..];
                continue;
            };
            out.push(Piece {
                what: What::Medium(crate::search::unescape(rest[7..end].trim())),
                raw: rest[..=end].into(),
                partner: None,
            });
            rest = &rest[end + 1..];
            continue;
        }
        let (skip, put) = tag(rest);
        if put == Some('<') {
            text(&mut out, "<");
            rest = &rest[skip..];
            continue;
        }
        let raw = &rest[..skip];
        rest = &rest[skip..];
        let (tag, ends) = (name(raw), raw.starts_with("</"));
        let what = if raw.starts_with("<!--") {
            What::Tag
        } else if tag == "br" {
            What::Break
        } else if let Some(medium) = crate::media::names(raw).into_iter().next() {
            What::Medium(medium)
        } else if BLOCKS.contains(&tag.as_str()) {
            What::Block
        } else {
            What::Tag
        };
        let at = out.len();
        let mut partner = None;
        if matches!(what, What::Block | What::Tag) && !raw.starts_with("<!--") {
            if !ends {
                open.push((tag, at));
            } else if let Some(i) = open.iter().rposition(|o| o.0 == tag) {
                partner = Some(open[i].1);
                open.truncate(i);
            }
        }
        if let Some(p) = partner {
            out[p].partner = Some(at);
        }
        out.push(Piece {
            what,
            raw: raw.into(),
            partner,
        });
    }
    text(&mut out, &rest.replace(['\n', '\r', '\t'], " "));
    out
}

/// Every letter with the piece it is in. A new line belongs to the pieces
/// that make it.
fn letters(pieces: &[Piece]) -> Vec<(char, usize, usize)> {
    let mut out: Vec<(char, usize, usize)> = vec![];
    // The first block that was passed since the last letter.
    let mut block: Option<usize> = None;
    for (i, p) in pieces.iter().enumerate() {
        match &p.what {
            What::Text(t) => {
                let blank = t.trim().is_empty();
                if let Some(from) = block
                    && !blank
                {
                    if !out.is_empty() {
                        out.push(('\n', from, i));
                    }
                    block = None;
                }
                // Spaces between blocks are nothing.
                if blank && block.is_some() {
                    continue;
                }
                out.extend(t.chars().map(|c| (c, i, i + 1)));
            }
            What::Break => {
                out.push(('\n', i, i + 1));
                block = None;
            }
            What::Block => block = block.or(Some(i)),
            What::Medium(_) | What::Tag => {}
        }
    }
    while out.last().is_some_and(|l| l.0.is_whitespace()) {
        out.pop();
    }
    out
}

/// What the user edits: no tags, no pictures.
pub fn text(field: &str) -> String {
    letters(&pieces(field)).iter().map(|l| l.0).collect()
}

/// Names of pictures and sounds, in order.
pub fn media(field: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for p in pieces(field) {
        if let What::Medium(m) = p.what
            && !out.contains(&m)
        {
            out.push(m);
        }
    }
    out
}

pub fn is_sound(name: &str) -> bool {
    let ending = name.rsplit_once('.').map_or("", |n| n.1);
    crate::media::SOUNDS
        .iter()
        .chain(&["mp4", "mkv", "mov", "avi", "mpg", "mpeg"])
        .any(|s| s.eq_ignore_ascii_case(ending))
}

/// How a field names a file.
pub fn medium(name: &str) -> String {
    if is_sound(name) {
        format!("[sound:{name}]")
    } else {
        hanstat_reading_core::anki_template::picture_tag(name)
    }
}

fn put(out: &mut String, c: char) {
    match c {
        '\n' => out.push_str("<br>"),
        '\r' => {}
        '&' => out.push_str("&amp;"),
        '<' => out.push_str("&lt;"),
        '>' => out.push_str("&gt;"),
        '\u{a0}' => out.push_str("&nbsp;"),
        c => out.push(c),
    }
}

/// Plain text as a field.
pub fn html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    text.trim().chars().for_each(|c| put(&mut out, c));
    out
}

/// Larger changes than this many letters times letters are taken as one.
const MOST: usize = 4_000_000;

/// Which old letters stay, and what is new before each of them (and at the
/// end).
fn compare(old: &[char], new: &[char]) -> (Vec<bool>, Vec<String>) {
    let mut kept = vec![true; old.len()];
    let mut more = vec![String::new(); old.len() + 1];
    let mut head = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let (a, b) = (&old[head..], &new[head..]);
    let tail = a.iter().rev().zip(b.iter().rev());
    let tail = tail.take_while(|(a, b)| a == b).count();
    let (a, b) = (&a[..a.len() - tail], &b[..b.len() - tail]);
    if b.is_empty() && !a.is_empty() {
        // Of "two three" goes "two " and not "wo t".
        let start = |at: usize| at == 0 || !old[at - 1].is_alphanumeric();
        let mut at = head;
        while !start(at) && old[at - 1] == old[at + a.len() - 1] {
            at -= 1;
        }
        if start(at) {
            head = at;
        }
    }
    if a.is_empty() || b.is_empty() || a.len() * b.len() > MOST {
        kept[head..head + a.len()].fill(false);
        more[head].extend(b);
        return (kept, more);
    }
    // The longest common text of what follows each pair.
    let wide = b.len() + 1;
    let mut best = vec![0u32; (a.len() + 1) * wide];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            best[i * wide + j] = if a[i] == b[j] {
                best[(i + 1) * wide + j + 1] + 1
            } else {
                best[(i + 1) * wide + j].max(best[i * wide + j + 1])
            };
        }
    }
    let (mut i, mut j, mut from) = (0, 0, 0);
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            (i, j) = (i + 1, j + 1);
            from = i;
        } else if j == b.len() || i < a.len() && best[(i + 1) * wide + j] >= best[i * wide + j + 1]
        {
            kept[head + i] = false;
            i += 1;
        } else {
            // Before what it replaces.
            more[head + from].push(b[j]);
            j += 1;
        }
    }
    (kept, more)
}

/// The field with another text and other media: those not in `media` go, and
/// new ones come last.
pub fn change(field: &str, new: &str, media: &[String]) -> String {
    let mut pieces = pieces(field);
    let old = letters(&pieces);
    let new = new.trim_end().replace("\r\n", "\n");
    let same_text = old.iter().map(|l| l.0).eq(new.chars());
    if same_text && self::media(field) == media {
        return field.to_owned();
    }
    let mut out: Vec<String> = vec![String::new(); pieces.len()];
    for (o, p) in out.iter_mut().zip(&pieces) {
        match &p.what {
            What::Text(t) if same_text => t.chars().for_each(|c| put(o, c)),
            What::Text(_) => {}
            What::Medium(m) if !media.contains(m) => {}
            _ => o.clone_from(&p.raw),
        }
    }
    let mut first = String::new();
    if !same_text {
        write(&mut pieces, &old, &new, &mut out, &mut first);
    }
    let mut html = first + &out.concat();
    for m in media.iter().filter(|m| !self::media(field).contains(m)) {
        if !is_sound(m) && !html.is_empty() && !html.ends_with('>') {
            html.push_str("<br>");
        }
        let _ = write!(html, "{}", medium(m));
    }
    html
}

fn write(
    pieces: &mut [Piece],
    old: &[(char, usize, usize)],
    new: &str,
    out: &mut [String],
    first: &mut String,
) {
    let was: Vec<char> = old.iter().map(|l| l.0).collect();
    let (kept, more) = compare(&was, &new.chars().collect::<Vec<_>>());
    let is_text = |pieces: &[Piece], i: usize| matches!(pieces[i].what, What::Text(_));
    // Text without letters of its own, such as spaces between blocks.
    let mut seen = vec![false; pieces.len()];
    old.iter().for_each(|l| seen[l.1] = true);
    for i in 0..=old.len() {
        if !more[i].is_empty() {
            // Beside the letter it replaces, else after the one before it.
            let here = old.get(i).filter(|_| !kept.get(i).unwrap_or(&true));
            let before = i.checked_sub(1).map(|i| &old[i]);
            let near = [here, before, old.get(i)];
            let to = near.into_iter().flatten().find(|l| is_text(pieces, l.1));
            let to = match to {
                Some(l) => &mut out[l.1],
                // After the last new line, or before all.
                None => before.map_or(&mut *first, |l| &mut out[l.2 - 1]),
            };
            more[i].chars().for_each(|c| put(to, c));
        }
        let Some(&(c, from, to)) = old.get(i) else {
            continue;
        };
        if is_text(pieces, from) {
            if kept[i] {
                put(&mut out[from], c);
            }
        } else if !kept[i] {
            join(pieces, from, to, out);
        }
    }
    // Bold around nothing.
    loop {
        let mut again = false;
        for i in 0..pieces.len() {
            let Some(end) = pieces[i].partner.filter(|&p| p > i) else {
                continue;
            };
            let inline = INLINE.contains(&name(&pieces[i].raw).as_str());
            if inline && !out[i].is_empty() && out[i + 1..end].iter().all(String::is_empty) {
                out[i].clear();
                out[end].clear();
                again = true;
            }
        }
        if !again {
            break;
        }
    }
}

/// Takes away the new line between two texts.
fn join(pieces: &[Piece], from: usize, to: usize, out: &mut [String]) {
    let mut left: Vec<usize> = (from..to)
        .filter(|&i| matches!(pieces[i].what, What::Break | What::Block))
        .collect();
    // `</div><div>` goes, and one block is left of two.
    let mut i = 0;
    while i + 1 < left.len() {
        let (a, b) = (&pieces[left[i]].raw, &pieces[left[i + 1]].raw);
        if a.starts_with("</") && !b.starts_with("</") && name(a) == name(b) {
            out[left[i]].clear();
            out[left[i + 1]].clear();
            left.drain(i..i + 2);
            i = i.saturating_sub(1);
        } else {
            i += 1;
        }
    }
    for i in left {
        out[i].clear();
        // Its other end stood for a new line of its own.
        if let Some(p) = pieces[i].partner {
            out[p] = if out[p].is_empty() || p + 1 == out.len() || p == 0 {
                String::new()
            } else {
                "<br>".into()
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_field_becomes_text() {
        for (field, seen) in [
            ("to forget; to &amp; <b>fro</b>", "to forget; to & fro"),
            ("one<br>two<div>three</div>", "one\ntwo\nthree"),
            ("<div>a</div><div>b</div>", "a\nb"),
            ("<ul>\n<li>x</li>\n<li>y</li>\n</ul>", "x\ny"),
            ("猫[sound:a.mp3]<img src=\"b.png\">", "猫"),
            ("<ruby>駅<rt>えき</rt></ruby>前", "駅前"),
            ("a &lt;b&gt; [note] 1 < 2", "a <b> [note] 1 < 2"),
            ("one<br><br>two<br>", "one\n\ntwo"),
            ("", ""),
        ] {
            assert_eq!(text(field), seen, "{field}");
            assert_eq!(change(field, seen, &media(field)), field, "{field}");
        }
    }

    #[test]
    fn what_is_not_changed_keeps_its_tags() {
        for (field, new, then) in [
            // Inside bold text, and beside it.
            (
                "one <b>two</b> three",
                "one twenty three",
                "one <b>twenty</b> three",
            ),
            (
                "one <b>two</b> three",
                "one two, three",
                "one <b>two,</b> three",
            ),
            (
                "一口下去，<b>忘掉</b>一件事。",
                "一口下去，忘记一件小事。",
                "一口下去，<b>忘记</b>一件小事。",
            ),
            ("one <b>two</b> three", "one three", "one three"),
            // Lines.
            ("a<br>b", "ab", "ab"),
            ("a<br>b", "a\nb\nc", "a<br>b<br>c"),
            ("<div>a</div><div>b</div>", "ab", "<div>ab</div>"),
            (
                "<ol><li>x</li><li>y</li><li>z</li></ol>",
                "x\ny!\nz",
                "<ol><li>x</li><li>y!</li><li>z</li></ol>",
            ),
            ("a<div>b</div>c", "ab\nc", "ab<br>c"),
            // From nothing, to nothing.
            ("", "1 < 2 & 3", "1 &lt; 2 &amp; 3"),
            ("<b>x</b>", "", ""),
            // Two places at once.
            (
                "<i>teh</i> cat sat on teh mat",
                "the cat sat on the mat",
                "<i>the</i> cat sat on the mat",
            ),
        ] {
            assert_eq!(change(field, new, &[]), then, "{field} -> {new}");
        }
    }

    #[test]
    fn pictures_and_sounds_come_and_go() {
        let names = |n: &[&str]| n.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
        let field = "猫[sound:a.mp3]<br><img src=\"b.png\" class=\"x\">";
        assert_eq!(media(field), names(&["a.mp3", "b.png"]));
        assert_eq!(
            change(field, "猫", &names(&["b.png"])),
            "猫<br><img src=\"b.png\" class=\"x\">"
        );
        assert_eq!(
            change("猫", "猫", &names(&["c.jpg"])),
            "猫<br><img src=\"c.jpg\">"
        );
        assert_eq!(change("猫", "狗", &names(&["d.ogg"])), "狗[sound:d.ogg]");
        assert_eq!(change("", "", &names(&["c.jpg"])), "<img src=\"c.jpg\">");
        // A text into a field that only has a picture.
        assert_eq!(
            change("<img src=\"c.jpg\">", "猫", &names(&["c.jpg"])),
            "猫<img src=\"c.jpg\">"
        );
    }
}
