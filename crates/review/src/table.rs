//! Cards from a table: CSV, TSV, or text that another program wrote, such as
//! Anki's own "Notes in plain text".

use crate::anki::{Stage, Watch, kinds, tell};
use crate::card::{self, Drawn, Files};
use crate::edit::{self, field};
use crate::own::Own;
use crate::store::{Act, Card, Deck, Note, Role, Store};
use crate::{Result, media, said, search};
use hanstat_reading_core::extract::{EncodingChoice, txt};
use hanstat_reading_core::lang::Lang;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

const LARGEST: u64 = 64 << 20;
const MOST_ROWS: usize = 200_000;
const MOST_COLUMNS: usize = 60;
/// What a guess looks at.
const SAMPLE: usize = 200;

/// Where a column goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum To {
    /// This field of the card type.
    Field(usize),
    Tags,
    Nowhere,
}

/// How the table becomes cards.
#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    pub own: Own,
    /// One that is here, else a new one of this name.
    pub deck: Option<i64>,
    pub deck_name: String,
    /// The first row names the columns.
    pub head: bool,
    pub columns: Vec<To>,
}

impl Shape {
    /// A field takes one column.
    pub fn set(&mut self, column: usize, to: To) {
        if let To::Field(_) = to {
            for c in self.columns.iter_mut().filter(|c| **c == to) {
                *c = To::Nowhere;
            }
        }
        if let Some(c) = self.columns.get_mut(column) {
            *c = to;
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    /// Of the file.
    pub name: String,
    rows: Vec<Vec<String>>,
    pub columns: usize,
    /// The cells are HTML.
    html: bool,
    /// Said by the file itself.
    deck: Option<String>,
    tags: Option<usize>,
    ignored: Vec<usize>,
    heading: Option<Vec<String>>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    /// Notes, and the cards they have.
    pub added: u32,
    pub cards: u32,
    pub updated: u32,
    /// Here already, as they are.
    pub here: u32,
    pub left_out: u32,
    pub why: &'static str,
}

/// Rows of cells. A quoted cell may hold anything, and `""` is a quote.
fn parse(text: &str, by: char, most: usize) -> Vec<Vec<String>> {
    let mut rows = vec![];
    let mut row: Vec<String> = vec![];
    let mut cell = String::new();
    let mut quoted = false;
    // At the start of a cell a quote opens it.
    let mut fresh = true;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            match c {
                '"' if chars.peek() == Some(&'"') => {
                    chars.next();
                    cell.push('"');
                }
                '"' => quoted = false,
                '\r' if chars.peek() == Some(&'\n') => {}
                c => cell.push(c),
            }
            continue;
        }
        match c {
            '"' if fresh => {
                quoted = true;
                fresh = false;
            }
            c if c == by => {
                row.push(std::mem::take(&mut cell));
                fresh = true;
            }
            '\r' if chars.peek() == Some(&'\n') => {}
            '\n' | '\r' => {
                row.push(std::mem::take(&mut cell));
                fresh = true;
                rows.push(std::mem::take(&mut row));
                if rows.len() >= most {
                    return rows;
                }
            }
            c => {
                fresh = false;
                cell.push(c);
            }
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    rows
}

/// The sign between the cells: the one that cuts most rows alike.
fn separator(text: &str) -> char {
    let score = |by: char| {
        let rows = parse(text, by, 60);
        let mut sizes: HashMap<usize, usize> = HashMap::new();
        let rows = rows
            .iter()
            .filter(|r| r.len() > 1 || !r[0].trim().is_empty());
        let mut all = 0;
        for r in rows {
            all += 1;
            *sizes.entry(r.len()).or_default() += 1;
        }
        let (size, alike) = sizes
            .into_iter()
            .max_by_key(|&(size, n)| (n, size))
            .unwrap_or((1, 0));
        if size < 2 {
            0
        } else {
            alike * 1000 / all.max(1)
        }
    };
    // Of equals the first one: a comma is also in sentences.
    let mut best = ('\t', score('\t'));
    for by in [';', ',', '|'] {
        let n = score(by);
        if n > best.1 {
            best = (by, n);
        }
    }
    best.0
}

fn cjk(c: char) -> bool {
    matches!(c as u32, 0x3040..=0x30FF | 0x3400..=0x9FFF | 0xAC00..=0xD7AF | 0x20000..=0x3FFFF)
}

impl Table {
    pub fn open(path: &Path, name: &str) -> Result<Self> {
        if std::fs::metadata(path)?.len() > LARGEST {
            return said("This table is too large. Up to 64 MB can be read.");
        }
        Self::read(&std::fs::read(path)?, name)
    }

    pub fn read(bytes: &[u8], name: &str) -> Result<Self> {
        if bytes.starts_with(b"PK") {
            return said(
                "This is not a plain table. In a spreadsheet, save it as CSV first; a file from Anki opens with “A file from Anki”.",
            );
        }
        let text = txt::decode(bytes, EncodingChoice::Auto).0;
        if text.contains('\0') {
            return said("This file is not a table.");
        }
        let mut rest = text.trim_start_matches('\u{feff}');
        let mut out = Self {
            name: name.into(),
            rows: vec![],
            columns: 0,
            html: false,
            deck: None,
            tags: None,
            ignored: vec![],
            heading: None,
        };
        let (mut by, mut html) = (None, None);
        // Anki writes what it knows above the table.
        while let Some(line) = rest.strip_prefix('#') {
            let (line, after) = line.split_once('\n').unwrap_or((line, ""));
            let Some((key, value)) = line.trim_end().split_once(':') else {
                break;
            };
            let at = value
                .trim()
                .parse::<usize>()
                .ok()
                .and_then(|n| n.checked_sub(1));
            match key.trim().to_lowercase().as_str() {
                "separator" => {
                    by = match value.trim().to_lowercase().as_str() {
                        "tab" | "\\t" => Some('\t'),
                        "comma" => Some(','),
                        "semicolon" => Some(';'),
                        "pipe" => Some('|'),
                        "colon" => Some(':'),
                        "space" => Some(' '),
                        _ => value.chars().next(),
                    }
                }
                "html" => html = Some(value.trim().eq_ignore_ascii_case("true")),
                "deck" => out.deck = Some(value.trim().to_owned()),
                "tags column" => out.tags = at,
                "deck column" | "notetype column" | "guid column" => out.ignored.extend(at),
                "columns" => {
                    let by = by.unwrap_or('\t');
                    out.heading = parse(value.trim_end(), by, 1).pop();
                }
                "notetype" | "tags" => {}
                _ => break,
            }
            rest = after;
        }
        let by = by.unwrap_or_else(|| separator(rest));
        let mut rows = parse(rest, by, MOST_ROWS + 1);
        if rows.len() > MOST_ROWS {
            return said("This table has too many rows. Up to 200,000 can be read.");
        }
        rows.retain(|r| r.iter().any(|c| !c.trim().is_empty()));
        if rows.is_empty() {
            return said("This table is empty.");
        }
        for row in &mut rows {
            row.truncate(MOST_COLUMNS);
        }
        out.columns = rows.iter().map(Vec::len).max().unwrap_or(0);
        out.html = html.unwrap_or_else(|| {
            let tag = |c: &String| {
                ["<br", "<div", "<b>", "<img", "<span", "[sound:"]
                    .iter()
                    .any(|t| c.contains(t))
            };
            rows.iter().take(SAMPLE).flatten().any(tag)
        });
        out.rows = rows;
        Ok(out)
    }

    /// Rows, without the one with the names.
    pub fn len(&self, head: bool) -> usize {
        self.rows.len() - usize::from(head && self.rows.len() > 1)
    }
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    fn body(&self, head: bool) -> &[Vec<String>] {
        &self.rows[self.rows.len() - self.len(head)..]
    }

    fn cell(&self, row: &[String], column: usize) -> String {
        let cell = row.get(column).map_or("", String::as_str);
        if self.html {
            cell.trim().to_owned()
        } else {
            field::html(cell).replace('\n', "<br>")
        }
    }

    /// The name of a column and an example of what is in it.
    pub fn column(&self, n: usize, head: bool) -> (String, String) {
        let named = self.heading.as_ref().and_then(|h| h.get(n));
        let named = named.or_else(|| self.rows[0].get(n).filter(|_| head && self.rows.len() > 1));
        let name = named.map(|n| n.trim()).filter(|n| !n.is_empty());
        let example = self.body(head).iter().take(SAMPLE);
        let mut example = example
            .map(|r| search::plain(&self.cell(r, n)))
            .find(|c| !c.is_empty())
            .unwrap_or_default();
        if let Some((end, _)) = example.char_indices().nth(40) {
            example.truncate(end);
            example.push('…');
        }
        (
            name.map_or_else(|| format!("Column {}", n + 1), str::to_owned),
            example,
        )
    }

    /// Whether the first row looks like names, not like a card.
    fn has_head(&self) -> bool {
        if self.heading.is_some() || self.rows.len() < 2 {
            return false;
        }
        let first = &self.rows[0];
        let filled: Vec<&String> = first.iter().filter(|c| !c.trim().is_empty()).collect();
        let name = |c: &&&String| {
            let roles = kinds::by_name(std::slice::from_ref(**c));
            let more = ["tags", "tag", "level", "deck", "lesson", "id", "pos"];
            roles[0] != Role::Other || more.contains(&c.trim().to_lowercase().as_str())
        };
        if filled.len() > 1 && filled.iter().filter(name).count() * 2 >= filled.len() {
            return true;
        }
        // Latin letters above a column of characters.
        (0..self.columns).any(|n| {
            let has = |r: &Vec<String>| r.get(n).is_some_and(|c| c.chars().any(cjk));
            let below = self.rows[1..].iter().take(SAMPLE);
            let named = first.get(n).is_some_and(|c| !c.trim().is_empty());
            named && !has(first) && below.len() > 2 && below.clone().all(has)
        })
    }

    /// The best guess, for the user to look at.
    pub fn guess(&self) -> Shape {
        let head = self.has_head();
        let stem = Path::new(&self.name).file_stem().and_then(|s| s.to_str());
        let cloze = self
            .body(head)
            .iter()
            .take(SAMPLE)
            .any(|r| r.iter().any(|c| !card::cloze::numbers(c).is_empty()));
        let own = if cloze { Own::Gaps } else { Own::Word };
        let deck = self.deck.as_deref().or(stem).unwrap_or("Cards");
        Shape {
            own,
            deck: None,
            deck_name: deck.replace("::", " · "),
            head,
            columns: self.guess_columns(own, head),
        }
    }

    /// Where the columns go in a card of this type.
    pub fn guess_columns(&self, own: Own, head: bool) -> Vec<To> {
        let roles = own.roles();
        let targets = targets(own);
        let mut out = vec![To::Nowhere; self.columns];
        let free = |out: &[To], to: To| !out.contains(&to);
        let used = |n: usize| !self.ignored.contains(&n) && self.tags != Some(n);
        if let Some(n) = self.tags.filter(|n| *n < out.len()) {
            out[n] = To::Tags;
        }
        let named = head || self.heading.is_some();
        for n in (0..self.columns).filter(|n| named && used(*n)) {
            let name = self.column(n, head).0;
            let small = name.trim().to_lowercase();
            if matches!(small.as_str(), "tags" | "tag" | "level" | "hsk" | "lesson")
                && free(&out, To::Tags)
            {
                out[n] = To::Tags;
                continue;
            }
            let role = kinds::by_name(std::slice::from_ref(&name))[0];
            let at = |(to, _): &&(To, &str)| match to {
                To::Field(i) => role != Role::Other && roles[*i] == role,
                _ => false,
            };
            if let Some((to, _)) = targets.iter().find(at)
                && free(&out, *to)
            {
                out[n] = *to;
            }
        }
        let sample: Vec<&Vec<String>> = self.body(head).iter().take(SAMPLE).collect();
        // Of each column: whether it is in characters, and how long it is.
        let looks = |n: usize| {
            let cells = sample
                .iter()
                .map(|r| search::plain(&self.cell(r, n)))
                .filter(|c| !c.is_empty());
            let (mut all, mut own, mut long, mut tones, mut numbers) = (0, 0, 0, 0, 0);
            for c in cells {
                all += 1;
                own += usize::from(c.chars().any(cjk));
                long += c.chars().count();
                let marks = "āáǎàēéěèīíǐìōóǒòūúǔùǖǘǚǜ";
                tones += usize::from(c.chars().any(|c| marks.contains(c)));
                numbers += usize::from(c.chars().all(|c| c.is_ascii_digit() || c == '.'));
            }
            (
                all,
                own * 2 > all,
                long / all.max(1),
                tones * 2 > all,
                numbers == all,
            )
        };
        let field = |role: Role| {
            let at = roles.iter().position(|r| *r == role)?;
            targets.iter().find(|t| t.0 == To::Field(at)).map(|t| t.0)
        };
        let give = |out: &mut Vec<To>, n: usize, role: Role| {
            if let Some(to) = field(role).filter(|t| !out.contains(t)) {
                out[n] = to;
                return true;
            }
            false
        };
        let first = if own == Own::Gaps {
            Role::Sentence
        } else {
            Role::Word
        };
        let open: Vec<usize> = (0..self.columns)
            .filter(|&n| used(n) && out[n] == To::Nowhere && looks(n).0 > 0 && !looks(n).4)
            .collect();
        if own == Own::Gaps {
            let has = |n: &usize| {
                let cloze = |r: &&Vec<String>| {
                    r.get(*n)
                        .is_some_and(|c| !card::cloze::numbers(c).is_empty())
                };
                sample.iter().any(cloze)
            };
            let text = open.iter().copied().find(has).or(open.first().copied());
            if let Some(text) = text {
                give(&mut out, text, first);
            }
            if let Some(extra) = open
                .iter()
                .find(|n| out[**n] == To::Nowhere && Some(**n) != text)
            {
                give(&mut out, *extra, Role::Notes);
            }
            return out;
        }
        let characters = open.iter().any(|&n| looks(n).1);
        for &n in &open {
            // With names above them, only what is missing is guessed.
            let has_word = field(first).is_some_and(|t| out.contains(&t));
            if named && has_word && field(Role::Meaning).is_some_and(|t| out.contains(&t)) {
                break;
            }
            let (_, own_script, long, tones, _) = looks(n);
            let _ = match (characters, own_script) {
                (true, true) if long <= 8 => {
                    give(&mut out, n, Role::Word) || give(&mut out, n, Role::Reading)
                }
                (true, true) => give(&mut out, n, Role::Sentence) || give(&mut out, n, Role::Word),
                (true, false) if tones => give(&mut out, n, Role::Reading),
                (true, false) => {
                    give(&mut out, n, Role::Meaning) || give(&mut out, n, Role::Translation)
                }
                _ => {
                    give(&mut out, n, Role::Word)
                        || give(&mut out, n, Role::Meaning)
                        || give(&mut out, n, Role::Sentence)
                        || give(&mut out, n, Role::Translation)
                }
            };
        }
        // A column with the word in longer text, whatever it is called.
        if let Some(word) = field(Role::Word).and_then(|to| out.iter().position(|t| *t == to)) {
            let sentence = |n: &usize| {
                let (mut all, mut yes) = (0, 0);
                for r in &sample {
                    let text = |n| search::plain(&self.cell(r, n));
                    let (word, text) = (text(word), text(*n));
                    if !word.is_empty() && !text.is_empty() {
                        all += 1;
                        yes += usize::from(kinds::is_sentence_with(&word, &text));
                    }
                }
                yes * 2 > all
            };
            let left = |n: &usize| out[*n] == To::Nowhere && sentence(n);
            if let Some(n) = open.iter().copied().find(left) {
                give(&mut out, n, Role::Sentence);
            }
        }
        out
    }

    /// The fields and tags of a row.
    fn note(&self, row: &[String], shape: &Shape) -> (Vec<String>, Vec<String>) {
        let mut fields = vec![String::new(); shape.own.roles().len()];
        let mut tags = String::new();
        for (n, to) in shape.columns.iter().enumerate() {
            let cell = self.cell(row, n);
            if cell.is_empty() {
                continue;
            }
            match to {
                To::Field(at) if *at < fields.len() => {
                    if !fields[*at].is_empty() {
                        fields[*at].push_str("<br>");
                    }
                    fields[*at].push_str(&cell);
                }
                To::Tags => {
                    // A tag has no spaces; words apart are tags apart only if
                    // Anki wrote them.
                    let plain = search::plain(&cell);
                    let own = self.tags.is_some();
                    let each = plain.split(|c: char| matches!(c, ',' | ';') || own && c == ' ');
                    for t in each.map(str::trim).filter(|t| !t.is_empty()) {
                        tags.push_str(&t.split_whitespace().collect::<Vec<_>>().join("_"));
                        tags.push(' ');
                    }
                }
                _ => {}
            }
        }
        (fields, tags.split_whitespace().map(str::to_owned).collect())
    }

    /// Notes there will be, and rows that are left out.
    pub fn count(&self, shape: &Shape) -> (u32, u32) {
        let kind = shape.own.kind();
        let body = self.body(shape.head);
        let good = body.iter().filter(|r| {
            let note = Note::new(kind.id, None, self.note(r, shape).0);
            good(shape.own, &note)
        });
        let good = good.count() as u32;
        (good, body.len() as u32 - good)
    }

    /// The card of row `n`, without the one with the names.
    pub fn preview(&self, shape: &Shape, n: usize) -> Drawn {
        struct None_;
        impl Files for None_ {
            fn file(&self, _: &str) -> Option<(PathBuf, String)> {
                None
            }
        }
        let kind = shape.own.kind();
        let row = self.body(shape.head).get(n).map_or(&[][..], Vec::as_slice);
        let (fields, _) = self.note(row, shape);
        let note = Note::new(kind.id, language(&fields, None), fields);
        card::draw_with(&None_, &kind, &note, 0, &card::Place::default())
    }
}

/// Where the columns can go, and what that is called.
pub fn targets(own: Own) -> Vec<(To, &'static str)> {
    let names: &[(&str, &str)] = match own {
        Own::Word | Own::Write => &[
            ("Word", "Word"),
            ("Reading", "Reading"),
            ("Meaning", "Meaning"),
            ("Sentence", "Sentence"),
            ("Translation", "Translation"),
            ("Pitch", "Pitch accent"),
            ("Dictionaries", "More dictionaries"),
            ("Source", "Source"),
        ],
        Own::Sides => &[("Front", "Front"), ("Back", "Back"), ("Source", "Source")],
        Own::Gaps | Own::Picture => &[
            ("Text", "Text with cloze"),
            ("Extra", "Shown with the answer"),
            ("Source", "Source"),
        ],
    };
    let mut out: Vec<(To, &str)> = names
        .iter()
        .filter_map(|(field, name)| Some((To::Field(own.at(field)?), *name)))
        .collect();
    out.push((To::Tags, "Tags"));
    out.push((To::Nowhere, "Not used"));
    out
}

/// Why a row makes no card.
pub fn why(own: Own) -> &'static str {
    match own {
        Own::Word | Own::Write => "they have no word",
        Own::Sides => "a side is empty",
        Own::Gaps => "they have no cloze, such as {{c1::word}}",
        Own::Picture => "they have no picture",
    }
}

fn good(own: Own, note: &Note) -> bool {
    let filled = |n: usize| {
        note.fields
            .get(n)
            .is_some_and(|f| !search::plain(f).is_empty() || !media::names(f).is_empty())
    };
    match own {
        Own::Word | Own::Write => filled(0),
        Own::Sides => filled(0) && filled(1),
        Own::Gaps => note
            .fields
            .first()
            .is_some_and(|f| !card::cloze::numbers(f).is_empty()),
        Own::Picture => filled(0),
    }
}

fn language(fields: &[String], deck: Option<Lang>) -> Option<Lang> {
    let first = search::plain(&fields[0]);
    edit::word_lang(&first, deck)
}

/// Adds the cards, in one step that can be undone. The same table again
/// changes what is different in it and adds what is new.
pub fn import(store: &mut Store, table: &Table, shape: &Shape, watch: Watch) -> Result<Report> {
    if shape.columns.iter().all(|c| !matches!(c, To::Field(0))) {
        return said("Choose which column holds the front of the card.");
    }
    store.act("Import a table", |act| add(act, table, shape, watch))
}

fn add(act: &Act, table: &Table, shape: &Shape, watch: Watch) -> Result<Report> {
    let body = table.body(shape.head);
    let mut report = Report {
        why: why(shape.own),
        ..Report::default()
    };
    // Characters alone may be Chinese or Japanese: kana anywhere decide it.
    let all: String = body
        .iter()
        .take(SAMPLE)
        .flat_map(|r| table.note(r, shape).0)
        .collect::<Vec<_>>()
        .join("\n");
    let guessed = edit::guess(&search::plain(&all));
    let kind = shape.own.ready(act)?;
    let mut deck = match shape.deck {
        Some(id) => Deck::read(act, id)?,
        None => None,
    };
    let name = shape.deck_name.trim();
    if deck.is_none() {
        let same = |d: &Deck| d.parent.is_none() && d.name == name;
        deck = Deck::all(act)?.into_iter().find(same);
    }
    let mut seen: HashSet<String> = HashSet::new();
    for (done, row) in body.iter().enumerate() {
        tell(watch, Stage::Notes, done, body.len())?;
        let (fields, tags) = table.note(row, shape);
        let mut note = Note::new(kind.id, None, fields);
        if !good(shape.own, &note) {
            report.left_out += 1;
            continue;
        }
        // The same word with another reading is another word.
        let reading = own_reading(shape.own, &note);
        let key = format!(
            "{:?}\u{1f}{}\u{1f}{reading}",
            shape.own,
            search::plain(&note.fields[0])
        );
        let mut n = 1;
        let guid = loop {
            let sum = Sha256::digest(format!("{key}\u{1f}{n}").as_bytes());
            let sum: String = sum[..10].iter().map(|b| format!("{b:02x}")).collect();
            let guid = format!("yedu-t{sum}");
            if seen.insert(guid.clone()) {
                break guid;
            }
            n += 1;
        };
        if let Some(mut was) = Note::by_guid(act, &guid)? {
            let mut changed = false;
            if was.kind == kind.id {
                if was.fields.len() < note.fields.len() {
                    was.fields.resize(note.fields.len(), String::new());
                }
                for to in &shape.columns {
                    if let To::Field(at) = to
                        && let Some(incoming) = note.fields.get_mut(*at)
                        && !incoming.is_empty()
                        && was.fields.get(*at).is_some_and(|cur| cur != incoming)
                    {
                        was.fields[*at] = std::mem::take(incoming);
                        changed = true;
                    }
                }
            }
            if changed {
                act.put_note(was)?;
                report.updated += 1;
            } else {
                report.here += 1;
            }
            continue;
        }
        let deck = match &deck {
            Some(d) => d,
            None if name.is_empty() => return said("The new deck needs a name."),
            None => deck.insert(act.add_deck(name, None, guessed)?),
        };
        note.guid = guid;
        note.tags = tags;
        note.lang = language(&note.fields, deck.lang.or(guessed));
        let cards = edit::cards(&kind, &note);
        let id = note.id;
        act.put_note(note)?;
        for ord in cards {
            act.put_card(&Card::new(id, ord, deck.id))?;
            report.cards += 1;
        }
        report.added += 1;
    }
    tell(watch, Stage::Notes, body.len(), body.len())?;
    Ok(report)
}

fn own_reading(own: Own, note: &Note) -> String {
    let at = own
        .at("Reading")
        .filter(|_| matches!(own, Own::Word | Own::Write));
    at.and_then(|at| note.fields.get(at))
        .map_or_else(String::new, |f| search::plain(f))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Table {
        Table::read(text.as_bytes(), "words.csv").unwrap()
    }
    fn word(name: &str) -> To {
        To::Field(Own::Word.at(name).unwrap())
    }
    fn bring(s: &mut Store, t: &Table, shape: &Shape) -> Report {
        import(s, t, shape, &mut |_, _, _| true).unwrap()
    }

    #[test]
    fn quotes_breaks_and_separators() {
        let t = read("a,\"b, \"\"c\"\"\r\nd\"\r\ne,f\r\n\r\n");
        assert_eq!(t.rows, [["a", "b, \"c\"\nd"], ["e", "f"]]);
        assert_eq!(
            read("忘掉;to forget, to lose\n记得;to remember, to recall\n").columns,
            2
        );
        assert_eq!(read("a\tb, c\nd\te\n").columns, 2);
        // A list of words is a table with one column.
        let t = read("忘掉\n记得\n");
        assert_eq!((t.columns, t.guess().columns), (1, vec![word("Word")]));
        assert!(Table::read(b"PK\x03\x04", "x.xlsx").is_err());
        assert!(Table::read(b"\n\n", "x.csv").is_err());
    }

    #[test]
    fn columns_by_name_and_by_content() {
        let t = read(
            "Front,Pinyin,English,Example,Level\n忘掉,wàngdiào,to forget,一口下去，什么都忘掉了。,HSK 4\n,x,y,z,HSK 1\n",
        );
        let shape = t.guess();
        assert!(shape.head);
        let want = ["Word", "Reading", "Meaning", "Sentence"].map(word);
        assert_eq!(shape.columns[..4], want);
        assert_eq!(shape.columns[4], To::Tags);
        assert_eq!(
            (shape.deck_name.as_str(), t.count(&shape)),
            ("words", (1, 1))
        );
        assert_eq!(t.column(1, true), ("Pinyin".into(), "wàngdiào".into()));
        let t = read("1,忘掉,wàngdiào,to forget\n2,记得,jìde,to remember\n3,想,xiǎng,to think\n");
        let shape = t.guess();
        assert!(!shape.head);
        assert_eq!(
            shape.columns,
            [To::Nowhere, word("Word"), word("Reading"), word("Meaning")]
        );
        let t = read("Wort,Pinyin,English,Beispiel\n忘掉,wàngdiào,to forget,我忘掉了。\n");
        let want = ["Word", "Reading", "Meaning", "Sentence"].map(word);
        assert_eq!(t.guess().columns, want);
        let t = read("Haus\thouse\nBaum\ttree\n");
        assert_eq!(t.guess().columns, [word("Word"), word("Meaning")]);
    }

    #[test]
    fn a_table_from_anki() {
        let t = read(
            "#separator:tab\n#html:true\n#guid column:1\n#deck:Mining::Old\n#tags column:4\nx1\t{{c1::食べる}} ことが好き\t<b>to eat</b>\tverb n5\n",
        );
        let shape = t.guess();
        assert_eq!(
            (shape.own, shape.deck_name.as_str()),
            (Own::Gaps, "Mining · Old")
        );
        assert_eq!(
            shape.columns,
            [To::Nowhere, To::Field(0), To::Field(1), To::Tags]
        );
        let mut s = Store::in_memory().unwrap();
        let r = bring(&mut s, &t, &shape);
        assert_eq!((r.added, r.cards), (1, 1));
        let tags: String = s
            .query_row("SELECT tags FROM notes", [], |r| r.get(0))
            .unwrap();
        assert_eq!(tags, "verb n5");
    }

    #[test]
    fn the_same_table_again() {
        let mut s = Store::in_memory().unwrap();
        let t = read("忘掉,to forget\n记得,to remember\n,nothing\n忘掉,to lose\n");
        let shape = t.guess();
        let r = bring(&mut s, &t, &shape);
        assert_eq!((r.added, r.cards, r.left_out), (3, 3, 1));
        let r = bring(&mut s, &t, &shape);
        assert_eq!((r.added, r.updated, r.here), (0, 0, 3));
        let t = read("忘掉,to forget\n记得,to recall\n想,to think\n忘掉,to lose\n");
        let r = bring(&mut s, &t, &shape);
        assert_eq!((r.added, r.updated, r.here), (1, 1, 2));
        let decks: u32 = s
            .query_row("SELECT count(*) FROM decks", [], |r| r.get(0))
            .unwrap();
        assert_eq!(decks, 1);
        let note = |s: &Store| -> u32 {
            s.query_row("SELECT count(*) FROM notes", [], |r| r.get(0))
                .unwrap()
        };
        assert_eq!(note(&s), 4);
        s.undo().unwrap();
        assert_eq!(note(&s), 3);
    }

    #[test]
    fn text_is_not_markup() {
        let t = read("a < b,c & d\ne,f\n");
        let (fields, _) = t.note(&t.rows[0], &t.guess());
        assert_eq!(
            (fields[0].as_str(), fields[3].as_str()),
            ("a &lt; b", "c &amp; d")
        );
        assert!(!t.preview(&t.guess(), 0).guessed);
    }
}
