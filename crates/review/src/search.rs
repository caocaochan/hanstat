//! Finding notes. Fields become plain text, and every Chinese, Japanese and
//! Korean character a word of its own: so words of one or two characters are
//! found, which SQLite's trigram search can't do.

use crate::Result;
use crate::store::{Note, Role};
use crate::today::headline;
use hanstat_reading_core::lang::Lang;
use rusqlite::{Connection, params};
use unicode_normalization::UnicodeNormalization;

/// Where a field is searched, a column of the table `words`.
fn column(role: Role) -> usize {
    match role {
        Role::Word => 0,
        Role::Reading | Role::Furigana => 1,
        Role::Meaning | Role::Translation | Role::Glossary => 2,
        Role::Sentence | Role::SentenceReading => 3,
        _ => 4,
    }
}

/// Characters written without spaces between the words. Hangul too: 책 is to
/// be found in 책을.
fn alone(c: char) -> bool {
    matches!(c as u32, 0x3005..=0x3007 | 0x3041..=0x30FF | 0x3105..=0x312F | 0x31A0..=0x31BF
        | 0x31F0..=0x31FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF
        | 0x20000..=0x3FFFF)
}

/// The text as `words` holds it: full-width letters as plain ones, characters apart.
fn split(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 2);
    for c in text.nfkc() {
        if alone(c) {
            out.extend([' ', c, ' ']);
        } else {
            out.push(c);
        }
    }
    out
}

/// A field without markup: no tags, sounds or cloze marks, entities as what
/// they stand for. Readings in brackets follow the text they belong to.
pub fn plain(field: &str) -> String {
    let text = readings(&cloze(&untagged(field)));
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn untagged(field: &str) -> String {
    let mut out = String::with_capacity(field.len());
    let mut rest = field;
    while let Some(at) = rest.find(['<', '&', '[']) {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let (skip, put) = match rest.as_bytes()[0] {
            b'<' => tag(rest),
            b'&' => entity(rest),
            _ if rest.starts_with("[sound:") || rest.starts_with("[anki:") => rest
                .find(']')
                .map_or((1, Some('[')), |end| (end + 1, Some(' '))),
            _ => (1, Some('[')),
        };
        out.extend(put);
        rest = &rest[skip..];
    }
    out + rest
}

/// Entities as what they stand for.
pub(crate) fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let (skip, put) = entity(&rest[at..]);
        out.extend(put);
        rest = &rest[at + skip..];
    }
    out + rest
}

/// How long the tag is, and what stands in its place.
pub(crate) fn tag(s: &str) -> (usize, Option<char>) {
    if let Some(comment) = s.strip_prefix("<!--") {
        return (comment.find("-->").map_or(s.len(), |e| e + 7), None);
    }
    let name = s[1..].trim_start_matches('/');
    if !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return (1, Some('<'));
    }
    let name = &name[..name
        .find(|c: char| !c.is_ascii_alphanumeric())
        .unwrap_or(name.len())];
    // An attribute may contain `>`.
    let mut quote = None;
    let end = s.char_indices().find(|&(_, c)| {
        match quote {
            Some(q) if c == q => quote = None,
            None if c == '"' || c == '\'' => quote = Some(c),
            _ => {}
        }
        quote.is_none() && c == '>'
    });
    let Some((end, _)) = end else {
        return (s.len(), None);
    };
    for hidden in ["script", "style", "rt", "rp"] {
        if name.eq_ignore_ascii_case(hidden) && !s.starts_with("</") {
            let close = format!("</{hidden}");
            let from = s.as_bytes()[end..].windows(close.len());
            let at = from
                .into_iter()
                .position(|w| w.eq_ignore_ascii_case(close.as_bytes()));
            let Some(at) = at else { return (s.len(), None) };
            let close = end + at;
            return (
                s[close..].find('>').map_or(s.len(), |e| close + e + 1),
                None,
            );
        }
    }
    const INLINE: [&str; 13] = [
        "a", "b", "em", "font", "i", "mark", "rb", "ruby", "span", "strong", "sub", "sup", "u",
    ];
    let inline = INLINE.iter().any(|t| name.eq_ignore_ascii_case(t));
    (end + 1, (!inline).then_some(' '))
}

pub(crate) fn entity(s: &str) -> (usize, Option<char>) {
    let end = s.char_indices().take(12).find(|&(_, c)| c == ';');
    let Some((end, _)) = end else {
        return (1, Some('&'));
    };
    let name = &s[1..end];
    let number = |n: &str| match n.strip_prefix(['x', 'X']) {
        Some(hex) => u32::from_str_radix(hex, 16).ok(),
        None => n.parse().ok(),
    };
    let c = match name {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "nbsp" => Some(' '),
        _ => name
            .strip_prefix('#')
            .and_then(number)
            .and_then(char::from_u32),
    };
    c.map_or((1, Some('&')), |c| (end + 1, Some(c)))
}

/// `{{c1::word::hint}}` as `word`.
pub(crate) fn cloze(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    // For each cloze that is open: whether its hint has begun.
    let mut open: Vec<bool> = vec![];
    while let Some(c) = rest.chars().next() {
        let number = rest.strip_prefix("{{c").and_then(|r| {
            let digits = r.bytes().take_while(u8::is_ascii_digit).count();
            (digits > 0 && r[digits..].starts_with("::")).then_some(digits + 5)
        });
        let hidden = open.iter().any(|&hint| hint);
        if let Some(n) = number {
            open.push(false);
            rest = &rest[n..];
        } else if rest.starts_with("}}") && open.pop().is_some() {
            rest = &rest[2..];
        } else if rest.starts_with("::") && open.last() == Some(&false) {
            *open.last_mut().unwrap() = true;
            rest = &rest[2..];
        } else {
            if !hidden {
                out.push(c);
            }
            rest = &rest[c.len_utf8()..];
        }
    }
    out
}

/// `食[た]べる` as `食べる たべる`, so that both are found.
fn readings(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for part in s.split_inclusive(char::is_whitespace) {
        let bracket = part.char_indices().any(|(i, c)| {
            c == '[' && part[..i].chars().next_back().is_some_and(alone) && part[i..].contains(']')
        });
        if !bracket {
            out.push_str(part);
            continue;
        }
        let (mut text, mut read) = (String::new(), String::new());
        let mut rest = part;
        while let Some(at) = rest.find('[') {
            let (before, bracket) = rest.split_at(at);
            let Some(end) = bracket.find(']') else { break };
            // The reading stands for the characters before it, not the kana
            // in front of those.
            let from = before
                .trim_end_matches(|c: char| c as u32 >= 0x3400 || c == '々')
                .len();
            text.push_str(before);
            read.push_str(&before[..from]);
            read.push_str(&bracket[1..end]);
            rest = &bracket[end + 1..];
        }
        text.push_str(rest);
        read.push_str(rest);
        out.push_str(text.trim_end());
        out.push(' ');
        out.push_str(&read);
        out.push(' ');
    }
    out
}

/// Bring the entry of a note up to date. `None`: it was deleted.
pub(crate) fn index(db: &Connection, id: i64, note: Option<&Note>) -> Result<()> {
    db.prepare_cached("DELETE FROM words WHERE rowid=?1")?
        .execute([id])?;
    db.prepare_cached("DELETE FROM heads WHERE note=?1")?
        .execute([id])?;
    let Some(note) = note else { return Ok(()) };
    let roles: String = db
        .prepare_cached("SELECT roles FROM kinds WHERE id=?1")?
        .query_row([note.kind], |r| r.get(0))?;
    add(db, id, note, &serde_json::from_str::<Vec<Role>>(&roles)?)
}

fn add(db: &Connection, id: i64, note: &Note, roles: &[Role]) -> Result<()> {
    let mut to: [String; 6] = Default::default();
    for (i, field) in note
        .fields
        .iter()
        .enumerate()
        .filter(|(_, f)| !f.is_empty())
    {
        let role = roles.get(i).copied().unwrap_or_default();
        let column = &mut to[column(role)];
        column.push_str(&split(&plain(field)));
        column.push('\n');
    }
    to[5] = split(&note.tags.join(" "));
    let sql = "INSERT INTO words(rowid,word,reading,meaning,sentence,other,tags) VALUES(?1,?2,?3,?4,?5,?6,?7)";
    let [word, reading, meaning, sentence, other, tags] = &to;
    db.prepare_cached(sql)?
        .execute(params![id, word, reading, meaning, sentence, other, tags])?;
    let (word, real) = headline(note, roles);
    db.prepare_cached("INSERT INTO heads VALUES(?1,?2,?3,?4,?5,?6,?7)")?
        .execute(params![
            id,
            word,
            real,
            note.kind,
            note.lang.map(Lang::tag),
            note.source.as_ref().map(|s| &s.book),
            note.tags.join(" ")
        ])?;
    Ok(())
}

/// The entries of all notes again: after a note type's roles changed, or many
/// notes came in at once.
pub(crate) fn rebuild(db: &Connection, kind: Option<i64>) -> Result<()> {
    if kind.is_none() {
        db.execute("INSERT INTO words(words) VALUES('delete-all')", [])?;
        db.execute("DELETE FROM heads", [])?;
    }
    let mut q = db.prepare("SELECT id FROM notes WHERE ?1 IS NULL OR kind=?1 ORDER BY id")?;
    let ids = q
        .query_map([kind], |r| r.get(0))?
        .collect::<rusqlite::Result<Vec<i64>>>()?;
    for id in ids {
        index(db, id, Note::read(db, id)?.as_ref())?;
    }
    Ok(())
}

/// What the user typed as a query: all words, the last letters may be missing.
pub(crate) fn query(typed: &str) -> Option<String> {
    let term = |t: &str| {
        let term = split(t).replace('"', " ");
        let term = term.split_whitespace().collect::<Vec<_>>().join(" ");
        term.chars()
            .any(char::is_alphanumeric)
            .then(|| format!("\"{term}\"*"))
    };
    let terms: Vec<_> = typed.split_whitespace().filter_map(term).collect();
    (!terms.is_empty()).then(|| terms.join(" AND "))
}

/// Notes whose word begins like this.
pub(crate) fn begins(word: &str) -> Option<String> {
    let term = split(word).replace('"', " ");
    let term = term.split_whitespace().collect::<Vec<_>>().join(" ");
    let any = term.chars().any(char::is_alphanumeric);
    any.then(|| format!("word : ^ \"{term}\""))
}

/// Notes that contain everything typed, newest first. An empty search finds
/// nothing.
pub fn notes(db: &Connection, typed: &str, skip: u32, most: u32) -> Result<Vec<i64>> {
    let Some(query) = query(typed) else {
        return Ok(vec![]);
    };
    let sql = "SELECT rowid FROM words WHERE words MATCH ?1 ORDER BY rowid DESC LIMIT ?3 OFFSET ?2";
    let mut q = db.prepare_cached(sql)?;
    let ids = q.query_map(params![query, skip, most], |r| r.get(0))?;
    Ok(ids.collect::<rusqlite::Result<_>>()?)
}

pub fn count(db: &Connection, typed: &str) -> Result<u32> {
    let Some(query) = query(typed) else {
        return Ok(0);
    };
    let mut q = db.prepare_cached("SELECT count(*) FROM words WHERE words MATCH ?1")?;
    Ok(q.query_row([query], |r| r.get(0))?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markup_is_not_text() {
        for (field, text) in [
            ("<b>忘</b>掉", "忘掉"),
            ("one<br>two<div>three</div>", "one two three"),
            (
                "a &amp; b&nbsp;&lt;c&gt; &#x4F60;&#22909; R&D",
                "a & b <c> 你好 R&D",
            ),
            ("[sound:a.mp3]<img src=\"a>b.png\">猫", "猫"),
            ("<style>.x{}</style><script>1<2</script>x<!-- y -->z", "xz"),
            ("{{c1::忘掉::forget}}一件{{c2::事}}", "忘掉一件事"),
            ("{{c1::a {{c2::b::h}} c::hint}} d", "a b c d"),
            ("a::b }} 3 < 4 [note]", "a::b }} 3 < 4 [note]"),
            ("<ruby>駅<rt>えき</rt></ruby>前", "駅前"),
            ("<b", ""),
        ] {
            assert_eq!(plain(field), text, "{field}");
        }
    }

    #[test]
    fn readings_are_found_beside_the_text() {
        assert_eq!(plain("食[た]べる"), "食べる たべる");
        assert_eq!(plain("お 茶[ちゃ]を 飲[の]む"), "お 茶を ちゃを 飲む のむ");
    }
}
