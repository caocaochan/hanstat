//! Lays a card out by what its fields hold. The note types of Yomitan users
//! build their cards with scripts, so what they ask for is known here by
//! the fields that choose it. No code of their templates is used.

use super::html::{Reader, plain_line, text};
use super::*;
use crate::anki::kinds::Known;
use ego_tree::NodeRef;
use hanstat_reading_core::{ja, pinyin};
use scraper::{ElementRef, Html, Node};

/// What a card shows first.
enum Ask {
    /// The sentence only after a click.
    Word {
        sentence: bool,
    },
    Both,
    Sentence {
        word: bool,
    },
    /// Only heard; its text after a click.
    Sound {
        sentence: bool,
    },
    /// The sentence without the word.
    Gap,
    /// These fields.
    Fields(Vec<usize>),
}

fn simple(name: &str) -> String {
    let letters = name.chars().filter(|c| c.is_alphanumeric());
    letters.flat_map(char::to_lowercase).collect()
}

struct Fields<'a> {
    kind: &'a Kind,
    note: &'a Note,
}

impl<'a> Fields<'a> {
    fn get(&self, i: usize) -> &'a str {
        let field = self.note.fields.get(i).map_or("", String::as_str);
        // `&nbsp;` alone is an empty field, too.
        let text = field.trim_start().starts_with(['<', '&']) || field.trim().is_empty();
        let nothing = text && !field.contains("<img") && plain(field).is_empty();
        if nothing { "" } else { field }
    }
    /// All fields of a role that hold something.
    fn all(&self, role: Role) -> impl Iterator<Item = (usize, &'a str)> + '_ {
        let roles = self.kind.roles.iter().enumerate();
        roles
            .filter(move |(_, r)| **r == role)
            .map(|(i, _)| (i, self.get(i)))
            .filter(|(_, f)| !f.is_empty())
    }
    fn one(&self, role: Role) -> &'a str {
        self.all(role).next().map_or("", |f| f.1)
    }
    fn set(&self, name: &str) -> bool {
        let at = self.kind.fields.iter().position(|f| simple(f) == name);
        at.is_some_and(|i| !self.get(i).is_empty())
    }
}

fn ask(known: Option<Known>, f: &Fields, ord: u32) -> Ask {
    let tap = Ask::Word { sentence: true };
    match known {
        Some(Known::Lapis | Known::Kiku | Known::LapisChinese) => {
            if f.set("isaudiocard") {
                let sentence = !f.one(Role::SentenceAudio).is_empty();
                Ask::Sound { sentence }
            } else if f.set("issentencecard") {
                Ask::Sentence { word: false }
            } else if f.set("iswordandsentencecard") {
                Ask::Both
            } else if f.set("isclickcard") {
                tap
            } else {
                Ask::Word { sentence: false }
            }
        }
        Some(Known::Senren) => {
            if f.set("audiocard") {
                let sentence = !f.one(Role::SentenceAudio).is_empty();
                Ask::Sound { sentence }
            } else if f.set("sentencecard") {
                Ask::Sentence { word: true }
            } else {
                tap
            }
        }
        Some(Known::Jpmn) => match ord {
            0 if f.set("issentencecard") || f.set("istargetedsentencecard") => {
                Ask::Sentence { word: false }
            }
            0 if f.set("isclickcard") || f.set("ishovercard") => tap,
            1 => Ask::Sentence { word: false },
            3 => Ask::Gap,
            _ => Ask::Word { sentence: false },
        },
        Some(Known::Kaishi) => Ask::Both,
        // The other way round.
        Some(Known::Yedu) if ord == 1 => {
            let of = |role: Role| f.kind.roles.iter().position(|r| *r == role);
            Ask::Fields(
                [Role::Meaning, Role::Picture]
                    .into_iter()
                    .filter_map(of)
                    .collect(),
            )
        }
        Some(Known::Yedu) => Ask::Word { sentence: false },
        Some(Known::YeduWrite) => Ask::Word { sentence: false },
        Some(Known::Anki) | None => Ask::Fields(template::asks(f.kind, f.note, ord)),
    }
}

/// `MiscInfo` as "Misc info".
pub(crate) fn title(name: &str) -> String {
    let mut out = String::new();
    let mut last = ' ';
    for c in name.trim().chars() {
        let word = c.is_uppercase() && last.is_lowercase();
        if word || matches!(c, '_' | '-') {
            out.push(' ');
        }
        if !matches!(c, '_' | '-') {
            if out.is_empty() {
                out.extend(c.to_uppercase());
            } else if word {
                out.extend(c.to_lowercase());
            } else {
                out.push(c);
            }
        }
        last = c;
    }
    out
}

/// One example: what belongs to one sentence.
#[derive(Default)]
struct Example {
    at: Option<i64>,
    sentence: String,
    reading: String,
    translation: String,
    pictures: String,
    sounds: String,
    from: String,
}

type Group = (Option<String>, String);

/// Splits a field into its examples: marked by an id (Kiku) or by their
/// order (Senren). What has no mark comes last.
fn groups(field: &str) -> Vec<Group> {
    if !field.contains("data-group-id") && !field.contains("group") {
        return vec![(None, field.to_owned())];
    }
    let parsed = Html::parse_fragment(field);
    let mut out: Vec<Group> = vec![];
    let mut rest = String::new();
    fn put(n: NodeRef<Node>, out: &mut Vec<Group>, rest: &mut String) {
        let html = |n: NodeRef<Node>| match n.value() {
            Node::Text(t) => t.replace('&', "&amp;").replace('<', "&lt;"),
            _ => ElementRef::wrap(n).map(|e| e.html()).unwrap_or_default(),
        };
        let Some(e) = n.value().as_element() else {
            return rest.push_str(&html(n));
        };
        let id = e.attr("data-group-id").map(str::to_owned);
        if id.is_some() || e.classes().any(|c| c == "group") {
            let same = |g: &&mut Group| id.is_some() && g.0 == id;
            let body = html(n);
            match out.iter_mut().find(same) {
                Some(g) => g.1.push_str(&body),
                None => out.push((id, body)),
            }
        } else {
            rest.push_str(&html(n));
        }
    }
    for n in parsed.root_element().children() {
        put(n, &mut out, &mut rest);
    }
    if !plain(&rest).is_empty() || rest.contains("<img") {
        out.push((None, rest));
    }
    out
}

/// Every picture or sound for itself.
fn singles(field: &str) -> Vec<String> {
    let mut out = vec![];
    let mut rest = field;
    while let Some(at) = [rest.find("<img"), rest.find("[sound:")]
        .into_iter()
        .flatten()
        .min()
    {
        rest = &rest[at..];
        let close = if rest.starts_with('<') { '>' } else { ']' };
        let end = rest.find(close).map_or(rest.len(), |e| e + 1);
        out.push(rest[..end].to_owned());
        rest = &rest[end..];
    }
    out
}

fn examples(f: &Fields) -> Vec<Example> {
    let sentence = groups(f.one(Role::Sentence));
    let ids = |g: &[Group]| g.iter().any(|g| g.0.is_some());
    let many = sentence.len();
    let mut out: Vec<Example> = sentence
        .iter()
        .map(|(id, s)| Example {
            // An id can be the moment the note was made.
            at: id.as_ref().and_then(|i| i.parse().ok()),
            sentence: s.clone(),
            ..Example::default()
        })
        .collect();
    let mut join = |field: &str, to: fn(&mut Example) -> &mut String, media: bool| {
        if field.is_empty() {
            return;
        }
        let mut parts = groups(field);
        if media && many > 1 && !ids(&parts) {
            let each = singles(field);
            if each.len() == many {
                parts = each.into_iter().map(|p| (None, p)).collect();
            }
        }
        if !ids(&parts) && !ids(&sentence) && parts.len() == many {
            for (e, p) in out.iter_mut().zip(parts) {
                to(e).push_str(&p.1);
            }
            return;
        }
        for (id, part) in parts {
            let at = sentence.iter().position(|s| s.0 == id);
            let at = at.unwrap_or(if id.is_some() { 0 } else { many - 1 });
            to(&mut out[at]).push_str(&part);
        }
    };
    let mut pictures: Vec<(usize, &str)> = f.all(Role::Picture).collect();
    // Those of the definition come after the scene.
    pictures.sort_by_key(|(i, _)| simple(&f.kind.fields[*i]).contains("definition"));
    for (_, field) in pictures {
        join(field, |e| &mut e.pictures, true);
    }
    join(f.one(Role::SentenceReading), |e| &mut e.reading, false);
    join(f.one(Role::Translation), |e| &mut e.translation, false);
    join(f.one(Role::SentenceAudio), |e| &mut e.sounds, true);
    if many > 1 {
        let misc = f.all(Role::Notes).find(|(_, n)| groups(n).len() == many);
        if let Some((_, misc)) = misc {
            join(misc, |e| &mut e.from, false);
        }
    }
    for e in &mut out {
        e.at = e.at.filter(|at| *at > 1_000_000_000_000);
    }
    out
}

/// `学校[がっこう]`: characters with their reading in brackets.
pub(super) fn with_reading(field: &str) -> bool {
    field.match_indices('[').any(|(at, _)| {
        let before = field[..at].chars().next_back();
        let inside = field[at + 1..].split(']').next().unwrap_or("");
        let kana = |c: char| matches!(c, '\u{3041}'..='\u{30ff}');
        before.is_some_and(|c| c as u32 >= 0x3400) && !inside.is_empty() && inside.chars().all(kana)
    })
}

/// Marks `word` in the lines, unless something is marked already.
fn mark(lines: &mut [Line], word: &str) {
    let spans = || lines.iter().flat_map(|l| &l.spans);
    if spans().any(|s| s.bold || s.accent) {
        // All marked means nothing.
        let all = spans().all(|s| s.bold || s.accent || s.text.trim().is_empty());
        for s in lines.iter_mut().flat_map(|l| &mut l.spans) {
            s.accent = (s.accent || s.bold) && !all;
            s.bold = s.accent;
        }
        return;
    }
    if word.is_empty() {
        return;
    }
    for line in lines {
        let whole = plain_line(line);
        let Some(from) = whole.find(word) else {
            continue;
        };
        let to = from + word.len();
        let mut at = 0;
        let mut out = vec![];
        for s in std::mem::take(&mut line.spans) {
            let (start, end) = (at, at + s.text.len());
            at = end;
            if end <= from || start >= to || s.text.is_empty() {
                out.push(s);
                continue;
            }
            // Characters with a reading above them stay together.
            let cut = |i: usize| i.clamp(start, end) - start;
            let (a, b) = if s.ruby.is_some() {
                (0, s.text.len())
            } else {
                (cut(from), cut(to))
            };
            for (range, hit) in [(0..a, false), (a..b, true), (b..s.text.len(), false)] {
                if !range.is_empty() {
                    out.push(Span {
                        text: s.text[range].into(),
                        bold: hit,
                        accent: hit,
                        ..s.clone()
                    });
                }
            }
        }
        line.spans = out;
        return;
    }
}

fn no_ruby(lines: &mut [Line]) {
    for s in lines.iter_mut().flat_map(|l| &mut l.spans) {
        s.ruby = None;
    }
}

/// Where the pitch falls: `[0]`, `0, 3`, or drawn with lines above.
fn pitches(f: &Fields, morae: usize) -> Vec<u8> {
    let mut out: Vec<u8> = vec![];
    for (_, field) in f.all(Role::Pitch) {
        let words = plain(&field.replace("</li>", ",").replace("</div>", ","));
        let numbers: Vec<&str> = words
            .split(|c: char| !c.is_ascii_digit())
            .filter(|n| !n.is_empty())
            .collect();
        let bare = !words.chars().any(|c| c.is_alphabetic());
        let inside = |n: &&str| bare || words.contains(&format!("[{n}]"));
        for n in numbers.iter().filter(|n| inside(n)) {
            if let Ok(n) = n.parse::<u8>()
                && usize::from(n) <= morae.max(1)
                && !out.contains(&n)
            {
                out.push(n);
            }
        }
    }
    if out.is_empty()
        && let Some(n) = f.all(Role::Pitch).find_map(|(_, field)| drawn_pitch(field))
    {
        let n = n.1;
        out.push(n);
    }
    out.truncate(4);
    out
}

/// Yomitan draws a line above the high part, with a corner where it falls.
/// The kana, and after how many of them it falls.
fn drawn_pitch(field: &str) -> Option<(String, u8)> {
    let html = Html::parse_fragment(field);
    let (mut line, mut falls, mut text) = (false, None, String::new());
    for n in html.root_element().descendants() {
        match n.value() {
            Node::Text(t) => text.push_str(t.trim()),
            Node::Element(e) => {
                // Only the first of several.
                if e.name() == "li" && !text.is_empty() {
                    break;
                }
                let css = e.attr("style").unwrap_or_default();
                line |= css.contains("border-top-style:solid") || css.contains("border-top:");
                if falls.is_none() && css.contains("border-right-style:solid") {
                    falls = Some(ja::morae(&text).len() as u8);
                }
            }
            _ => {}
        }
    }
    line.then(|| (text, falls.unwrap_or(0)))
}

pub(super) fn draw(
    files: &dyn Files,
    kind: &Kind,
    note: &Note,
    ord: u32,
    side: Option<Side>,
    to: &mut Drawn,
) {
    let f = Fields { kind, note };
    let known = kinds::known(&kind.fields, &kind.original);
    let known = known.filter(|k| *k != Known::Anki);
    let ask = match side {
        None => ask(known, &f, ord),
        Some(Side::Word) => Ask::Word { sentence: false },
        Some(Side::Both) => Ask::Both,
        Some(Side::Sentence) => Ask::Sentence { word: false },
        Some(Side::Audio) => Ask::Sound {
            sentence: f.one(Role::WordAudio).is_empty(),
        },
    };
    let mut card = Card {
        r: Reader::new(files, note, to),
        f,
        word: String::new(),
    };
    card.r.marks = true;
    let field = card.f.one(Role::Word);
    card.word = if with_reading(field) {
        plain(&template::brackets(field, |under, _, out| {
            out.push_str(under);
        }))
    } else {
        plain(field)
    }
    .replace('\n', " ");
    let examples = examples(&card.f);
    if known == Some(Known::YeduWrite) {
        let prompt = card.writing_prompt(note.lang, &examples);
        let question = card.writing_question_fallback(&prompt);
        let answer = card.answer(true, &examples);
        to.play_question = prompt.sounds.clone();
        to.play_answer = heard(&answer);
        to.writing = Some(prompt);
        to.question = question;
        to.answer = answer;
        return;
    }
    let mut question = card.question(&ask, &examples);
    let mut answer = card.answer(known.is_some(), &examples);
    if known == Some(Known::Yedu) && card.f.set("type") {
        let reading = plain(card.f.one(Role::Reading));
        let (text, loose) = match ord {
            1 => (card.word.clone(), false),
            _ if !reading.is_empty() => (reading, true),
            _ => (plain(card.f.one(Role::Meaning)), false),
        };
        if !text.is_empty() {
            question.push(Block::Type);
            answer.insert(answer.len().min(1), Block::Type);
            to.loose = loose;
            to.expects = Some(text);
        }
    }
    to.play_question = match ask {
        Ask::Sound { .. } | Ask::Fields(_) => heard(&question),
        _ => vec![],
    };
    to.play_answer = heard(&answer);
    to.question = question;
    to.answer = answer;
}

struct Card<'a, 'r> {
    r: Reader<'r>,
    f: Fields<'a>,
    word: String,
}

fn fold(title: &str, blocks: Vec<Block>) -> Option<Fold> {
    (!blocks.is_empty()).then(|| Fold {
        title: title.into(),
        blocks,
        ..Fold::default()
    })
}

fn folds(folds: Vec<Fold>) -> Option<Block> {
    (!folds.is_empty()).then_some(Block::Folds { folds })
}

impl Card<'_, '_> {
    fn writing_prompt(&mut self, lang: Option<Lang>, examples: &[Example]) -> WritingPrompt {
        let word = self.word.trim().to_owned();
        let reading_raw = {
            let mut furigana = self.f.one(Role::Furigana);
            let field = self.f.one(Role::Reading);
            let word_field = self.f.one(Role::Word);
            if furigana.is_empty() && with_reading(word_field) {
                furigana = word_field;
            }
            let (field, furigana) = if field.contains('[') {
                ("", field)
            } else {
                (field, furigana)
            };
            let mut r = plain(field);
            if r.is_empty() && furigana.contains('[') {
                r = plain(&template::brackets(furigana, |_, over, out| {
                    out.push_str(over);
                }));
            }
            r.replace('\n', " ").trim().to_owned()
        };
        let has_kana = |s: &str| s.chars().any(|c| matches!(c, '\u{3040}'..='\u{30ff}'));
        let prefer_ja = lang == Some(Lang::Ja)
            || (lang.is_none() && (has_kana(&word) || has_kana(&reading_raw)));

        let targets = crate::strokes::writing_targets(&word, prefer_ja);
        let target_strings: Vec<String> = targets.iter().map(|&(_, c)| c.to_string()).collect();

        let reading = if !reading_raw.is_empty() && reading_raw != word {
            toned(&reading_raw, &word)
        } else {
            Vec::new()
        };

        let mut sounds = Vec::new();
        for (_, field) in self.f.all(Role::WordAudio) {
            sounds.extend(self.r.sounds(field));
        }

        // Plain concise meaning, masking occurrences of the target word so it never spoils.
        let meaning_raw = {
            let mut parts = Vec::new();
            for (_, field) in self.f.all(Role::Meaning) {
                let p = plain(field);
                let t = p.trim();
                if !t.is_empty() {
                    parts.push(t.to_owned());
                }
            }
            parts.join(" · ")
        };
        let mut meaning = meaning_raw
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .take(3)
            .collect::<Vec<_>>()
            .join(" · ");
        if !word.is_empty() && word.chars().count() >= 1 && meaning.contains(&word) {
            meaning = meaning.replace(&word, "…");
        }
        if meaning.chars().count() > 220 {
            meaning = meaning.chars().take(219).collect::<String>() + "…";
        }

        // Clozed sentence from the first example (preserving HTML bold/highlight tags so
        // inflected, separable, or Traditional/Simplified book words cloze cleanly),
        // falling back to the book source sentence when the Sentence field is empty.
        let raw_sentence: &str = examples
            .first()
            .and_then(|e| {
                if !plain(&e.sentence).trim().is_empty() {
                    Some(e.sentence.as_str())
                } else if !plain(&e.reading).trim().is_empty() {
                    Some(e.reading.as_str())
                } else {
                    None
                }
            })
            .or_else(|| {
                self.f
                    .note
                    .source
                    .as_ref()
                    .map(|s| s.sentence.as_str())
                    .filter(|s| !s.trim().is_empty())
            })
            .unwrap_or("");
        let sentence = build_writing_sentence_html(raw_sentence, &word, &targets);

        WritingPrompt {
            word,
            prefer_ja,
            targets: target_strings,
            sentence,
            reading,
            meaning,
            sounds,
        }
    }

    /// Static fallback blocks for previews / card list inspection of a Writing card.
    fn writing_question_fallback(&self, prompt: &WritingPrompt) -> Vec<Block> {
        let mut out = Vec::new();
        if !prompt.sentence.is_empty() {
            let spans: Vec<Span> = prompt
                .sentence
                .iter()
                .map(|p| match p {
                    PromptPiece::Text { text: t } => text(t),
                    PromptPiece::Slot { .. } => Span {
                        accent: true,
                        bold: true,
                        ..text("［＿］")
                    },
                })
                .collect();
            out.push(Block::Text {
                style: Style::Sentence,
                lines: vec![Line {
                    spans,
                    center: true,
                    ..Line::default()
                }],
            });
        } else if !prompt.targets.is_empty() {
            let blanks = "［＿］".repeat(prompt.targets.len());
            out.push(Block::Text {
                style: Style::Sentence,
                lines: vec![Line {
                    spans: vec![Span {
                        accent: true,
                        bold: true,
                        ..text(&blanks)
                    }],
                    center: true,
                    ..Line::default()
                }],
            });
        }
        if !prompt.reading.is_empty() || !prompt.sounds.is_empty() {
            let reading_text: String = prompt.reading.iter().map(|t| t.text.as_str()).collect();
            let mut spans = Vec::new();
            if !reading_text.is_empty() {
                spans.push(text(&reading_text));
            }
            for &s in &prompt.sounds {
                spans.push(Span {
                    sound: Some(s),
                    ..Span::default()
                });
            }
            out.push(Block::Text {
                style: Style::Lead,
                lines: vec![Line {
                    spans,
                    center: true,
                    ..Line::default()
                }],
            });
        }
        if !prompt.meaning.is_empty() {
            out.push(Block::Text {
                style: Style::Quiet,
                lines: vec![Line {
                    spans: vec![text(&prompt.meaning)],
                    center: true,
                    ..Line::default()
                }],
            });
        }
        out
    }

    fn word_lines(&mut self) -> Vec<Line> {
        self.r.glosses = false;
        let field = self.f.one(Role::Word);
        let bare = with_reading(field).then(|| {
            template::brackets(field, |under, _, out| {
                out.push_str(under);
            })
        });
        let mut lines = self.r.lines(bare.as_deref().unwrap_or(field));
        self.r.glosses = true;
        lines.retain(|l| !l.spans.is_empty());
        for s in lines.iter_mut().flat_map(|l| &mut l.spans) {
            // Nothing stands out in a word.
            (s.bold, s.accent, s.small) = (false, false, false);
        }
        lines
    }

    fn word(&mut self, full: bool) -> Option<Block> {
        let mut lines = self.word_lines();
        if lines.is_empty() {
            return None;
        }
        let mut block = (vec![], vec![], vec![]);
        if full {
            let mut furigana = self.f.one(Role::Furigana);
            let field = self.f.one(Role::Reading);
            let word = self.f.one(Role::Word);
            if furigana.is_empty() && with_reading(word) {
                furigana = word;
            }
            // JPMN writes the reading as `偽者[にせもの]`.
            let (field, furigana) = if field.contains('[') {
                ("", field)
            } else {
                (field, furigana)
            };
            let mut reading = plain(field);
            if reading.is_empty() && furigana.contains('[') {
                reading = plain(&template::brackets(furigana, |_, over, out| {
                    out.push_str(over);
                }));
            }
            if reading.is_empty() && !furigana.contains("<ruby") {
                let mut pitch = self.f.all(Role::Pitch);
                reading = pitch
                    .find_map(|(_, field)| drawn_pitch(field))
                    .map_or(reading, |p| p.0);
            }
            let reading = reading.replace('\n', " ");
            let long = lines.len() > 1 || template::width(&lines[0]) > 24;
            let morae = ja::morae(&reading);
            let kana = !reading.is_empty()
                && reading
                    .chars()
                    .all(|c| matches!(c, '\u{3041}'..='\u{30ff}'));
            let falls = if kana && !long {
                pitches(&self.f, morae.len())
            } else {
                vec![]
            };
            if !falls.is_empty() {
                // A word in kana needs no reading above it.
                let above = morae.iter().filter(|_| reading != self.word);
                block.0 = above
                    .map(|m| Toned {
                        text: (*m).into(),
                        tone: 0,
                    })
                    .collect();
                block.1 = falls
                    .into_iter()
                    .map(|falls| Pitch {
                        high: ja::pitch_heights(falls, morae.len()),
                        after: falls == 0,
                        falls,
                        name: ja::Accent::of(falls, morae.len()).name(),
                    })
                    .collect();
            } else if furigana.contains('[') || furigana.contains("<ruby") {
                lines = self.r.lines(&template::furigana(furigana));
                // Above the whole word, as the readings of other cards are.
                if !long {
                    let spans = lines.iter().flat_map(|l| &l.spans);
                    let over = |s: &Span| s.ruby.clone().unwrap_or_else(|| s.text.clone());
                    let reading: String = spans.map(over).collect();
                    no_ruby(&mut lines);
                    if reading != self.word {
                        block.0 = toned(&reading, &self.word);
                    }
                }
            } else if !reading.is_empty() && reading != self.word {
                block.0 = toned(&reading, &self.word);
            }
            for (_, field) in self.f.all(Role::WordAudio) {
                block.2.extend(self.r.sounds(field));
            }
        }
        let bare = block.0.is_empty() && block.2.is_empty();
        if bare && (lines.len() > 1 || template::width(&lines[0]) > 24) {
            // A question in words, not one word.
            for l in &mut lines {
                l.center = true;
            }
            let style = Style::Lead;
            return Some(Block::Text { style, lines });
        }
        Some(Block::Word {
            lines,
            reading: block.0,
            pitch: block.1,
            sounds: block.2,
        })
    }

    fn sentence(&mut self, e: &Example, full: bool) -> Vec<Block> {
        let ruby = |s: &str| s.contains("<ruby") || (s.contains('[') && s.contains(']'));
        let reading = ruby(&e.reading) && full;
        let field = if reading || plain(&e.sentence).is_empty() {
            &e.reading
        } else {
            &e.sentence
        };
        let mut lines = self.r.lines(&template::furigana(field));
        if lines.is_empty() {
            return vec![];
        }
        if !full {
            no_ruby(&mut lines);
        }
        // The word can stand there in another form than on the card.
        let mut word = self.word.clone();
        if reading && !e.reading.contains("<b>") && !e.reading.contains("highlight") {
            let mut own = self.r.lines(&e.sentence);
            mark(&mut own, &self.word);
            let spans = own.iter().flat_map(|l| &l.spans);
            let hit: String = spans
                .skip_while(|s| !s.accent)
                .take_while(|s| s.accent)
                .map(|s| s.text.as_str())
                .collect();
            if !hit.is_empty() {
                word = hit;
            }
        }
        mark(&mut lines, &word);
        if full && let Some(last) = lines.last_mut() {
            let sounds = self.r.sounds(&e.sounds);
            last.spans.extend(sounds.into_iter().map(|s| Span {
                sound: Some(s),
                ..Span::default()
            }));
        }
        let mut out = vec![Block::Text {
            style: Style::Sentence,
            lines,
        }];
        // Pinyin of the whole sentence.
        let same = |a: &str, b: &str| plain(a).replace(' ', "") == plain(b).replace(' ', "");
        if full && !ruby(&e.reading) && !same(&e.sentence, &e.reading) {
            out.extend(self.r.blocks(&e.reading, Style::Quiet));
        }
        out
    }

    fn question(&mut self, ask: &Ask, examples: &[Example]) -> Vec<Block> {
        let first = &examples[0];
        let mut out = vec![];
        let mut later = vec![];
        match ask {
            Ask::Word { sentence } => {
                out.extend(self.word(false));
                if *sentence {
                    later.extend(fold("Sentence", self.sentence(first, false)));
                }
            }
            Ask::Both => {
                out.extend(self.word(false));
                out.extend(self.sentence(first, false));
            }
            Ask::Sentence { word } => {
                out.extend(self.sentence(first, false));
                if *word {
                    let word = self.word(false).into_iter().collect();
                    later.extend(fold("Word", word));
                }
            }
            Ask::Sound { sentence } => {
                let field = if *sentence {
                    first.sounds.as_str()
                } else {
                    self.f.one(Role::WordAudio)
                };
                let sounds = self.r.sounds(field);
                if !sounds.is_empty() {
                    out.push(Block::Word {
                        lines: vec![],
                        reading: vec![],
                        pitch: vec![],
                        sounds,
                    });
                    later.extend(fold("Sentence", self.sentence(first, false)));
                }
            }
            Ask::Gap => {
                let mut blocks = self.sentence(first, false);
                for b in &mut blocks {
                    if let Block::Text { lines, .. } = b {
                        gap(lines);
                    }
                }
                out.extend(blocks);
            }
            Ask::Fields(fields) => out = self.asked(fields, first),
        }
        if out.is_empty() {
            out.extend(self.word(false));
        }
        if out.is_empty() {
            out.extend(self.sentence(first, false));
        }
        if out.is_empty() {
            // Whatever there is.
            let any = (0..self.f.kind.fields.len()).find(|i| !self.f.get(*i).is_empty());
            if let Some(i) = any {
                out = self.r.blocks(self.f.get(i), Style::Lead);
            }
        }
        if !matches!(ask, Ask::Fields(_)) {
            out.extend(self.r.blocks(self.f.one(Role::Hint), Style::Quiet));
        }
        for b in &mut out {
            if let Block::Text { lines, .. } = b
                && template::short(lines)
            {
                for l in lines {
                    l.center = true;
                }
            }
        }
        out.extend(folds(later));
        out
    }

    /// The question of a note type that isn't known, by what its template
    /// shows.
    fn asked(&mut self, fields: &[usize], first: &Example) -> Vec<Block> {
        let roles = &self.f.kind.roles;
        // A script hides most of what it is given.
        let script = self.f.kind.templates.iter().any(|t| {
            let q = t.question.to_ascii_lowercase();
            q.contains("<script")
        });
        if script && fields.len() > 3 {
            return vec![];
        }
        let has = |role: Role| {
            let mut of = fields.iter().filter(|i| roles[**i] == role);
            of.next().is_some()
        };
        let (word, reading) = (has(Role::Word), has(Role::Reading) || has(Role::Furigana));
        let mut out = vec![];
        if word {
            let block = self.word(reading);
            out.extend(block.map(|b| match b {
                Block::Word {
                    lines,
                    reading,
                    pitch,
                    ..
                } => Block::Word {
                    lines,
                    reading,
                    pitch,
                    sounds: vec![],
                },
                b => b,
            }));
        } else if reading {
            let field = self.f.one(Role::Reading);
            let lines = self.r.lines(field);
            if !lines.is_empty() {
                out.push(Block::Word {
                    lines,
                    reading: vec![],
                    pitch: vec![],
                    sounds: vec![],
                });
            }
        }
        let sounds: Vec<usize> = fields
            .iter()
            .filter(|i| matches!(roles[**i], Role::WordAudio | Role::SentenceAudio))
            .flat_map(|i| self.r.sounds(self.f.get(*i)))
            .collect();
        match out.first_mut() {
            Some(Block::Word { sounds: s, .. }) => *s = sounds,
            _ if !sounds.is_empty() => out.push(Block::Word {
                lines: vec![],
                reading: vec![],
                pitch: vec![],
                sounds,
            }),
            _ => {}
        }
        if has(Role::Meaning) {
            out.extend(self.meaning());
        }
        if has(Role::Sentence) || has(Role::SentenceReading) {
            out.extend(self.sentence(first, false));
        }
        if has(Role::Translation) {
            out.extend(self.r.blocks(&first.translation, Style::Quiet));
        }
        for i in fields {
            let style = match roles[*i] {
                Role::Picture | Role::Other => Style::Body,
                Role::Hint | Role::Notes => Style::Quiet,
                _ => continue,
            };
            out.extend(self.r.blocks(self.f.get(*i), style));
        }
        out
    }

    /// The part of an entry the user marked when making the card, in Lapis and
    /// its relatives. It is the meaning then, and the entry can be unfolded.
    fn marked(&self) -> Option<usize> {
        let named = |i: usize| self.f.kind.fields[i].eq_ignore_ascii_case("SelectionText");
        self.f.all(Role::Meaning).map(|f| f.0).find(|i| named(*i))
    }

    fn meaning(&mut self) -> Vec<Block> {
        let mut fields: Vec<&str> = self.f.all(Role::Meaning).map(|f| f.1).collect();
        if let Some(i) = self.marked() {
            fields = vec![self.f.get(i)];
        }
        let mut out = vec![];
        for field in fields {
            out.extend(self.r.blocks(field, Style::Lead));
        }
        for b in &mut out {
            if let Block::Text { style, lines } = b {
                let wide: usize = lines.iter().map(template::width).sum();
                if lines.len() > 4 || wide > 160 {
                    *style = Style::Body;
                }
            }
        }
        out
    }

    fn answer(&mut self, known: bool, examples: &[Example]) -> Vec<Block> {
        let mut out: Vec<Block> = self.word(true).into_iter().collect();
        let mut meaning = self.meaning();
        let mut later = vec![];
        let marked = self.marked();
        let whole = self.f.all(Role::Meaning);
        let whole = whole.filter(|f| marked.is_some_and(|m| m != f.0));
        let entries: Vec<_> = whole.chain(self.f.all(Role::Glossary)).collect();
        for (i, field) in entries {
            let mut fold = fold(
                &title(&self.f.kind.fields[i]),
                self.r.blocks(field, Style::Body),
            );
            if let (Some(f), true) = (&mut fold, meaning.is_empty()) {
                f.open = true;
            }
            later.extend(fold);
        }
        if !meaning.is_empty() || !out.is_empty() {
            out.push(Block::Rule);
        }
        let paged = examples.len() > 1;
        let one = |card: &mut Self, e: &Example, mut blocks: Vec<Block>| {
            blocks.extend(card.sentence(e, true));
            blocks.extend(card.r.blocks(&e.translation, Style::Quiet));
            blocks.extend(card.r.blocks(&e.from, Style::Quiet));
            let pictures = card.r.pictures(&e.pictures);
            if pictures.is_empty() {
                blocks
            } else if blocks.is_empty() {
                vec![Block::Pictures { pictures }]
            } else {
                vec![Block::Split { blocks, pictures }]
            }
        };
        if paged {
            out.append(&mut meaning);
            let mut pages = vec![];
            for e in examples {
                pages.push(Page {
                    at: e.at,
                    blocks: one(self, e, vec![]),
                });
            }
            pages.retain(|p| !p.blocks.is_empty());
            out.push(Block::Pages { pages });
        } else {
            out.extend(one(self, &examples[0], meaning));
        }
        later.extend(self.frequency());
        for (i, field) in self.f.all(Role::Notes).collect::<Vec<_>>() {
            if paged && groups(field).len() == examples.len() {
                continue;
            }
            let blocks = self.r.blocks(field, Style::Quiet);
            let short = match &blocks[..] {
                [Block::Text { lines, .. }] => {
                    lines.iter().map(template::width).sum::<usize>() < 90
                }
                _ => false,
            };
            if short {
                out.extend(blocks);
            } else {
                later.extend(fold(&title(&self.f.kind.fields[i]), blocks));
            }
        }
        // Fields nobody knows are never lost. Those of the note types we
        // know hold data for their scripts.
        if !known {
            for (i, field) in self.f.all(Role::Other).collect::<Vec<_>>() {
                let blocks = self.r.blocks(field, Style::Body);
                later.extend(fold(&title(&self.f.kind.fields[i]), blocks));
            }
        }
        out.extend(folds(later));
        while out.last() == Some(&Block::Rule) {
            out.pop();
        }
        out
    }

    fn frequency(&mut self) -> Option<Fold> {
        let (_, field) = self.f.all(Role::Frequency).next()?;
        let sort = self.f.kind.fields.iter().position(|f| {
            let name = simple(f);
            name == "freqsort" || name == "frequencysort"
        });
        let words = plain(field);
        let number = |s: &str| {
            let s = s.trim();
            s.parse::<u32>().ok().filter(|n| *n > 0 && *n < 9_999_999)
        };
        let main = sort.and_then(|i| number(&plain(self.f.get(i))));
        let note = main.or_else(|| number(&words));
        let blocks = if number(&words).is_some() || words == "0" {
            vec![]
        } else if field.contains("frequencies__group") {
            let lines = frequencies(field);
            vec![Block::Text {
                style: Style::Quiet,
                lines,
            }]
        } else {
            self.r.blocks(field, Style::Quiet)
        };
        if note.is_none() && blocks.is_empty() {
            return None;
        }
        Some(Fold {
            title: "Frequency".into(),
            note: note.map(|n| n.to_string()).unwrap_or_default(),
            blocks,
            open: false,
        })
    }
}

/// JPMN writes the number and the list's name apart.
fn frequencies(field: &str) -> Vec<Line> {
    let html = Html::parse_fragment(field);
    let mut out = vec![];
    for n in html.root_element().descendants() {
        let Some(name) = n.value().as_element().and_then(|e| e.attr("data-details")) else {
            continue;
        };
        let words = n.descendants().filter_map(|d| d.value().as_text());
        let number = words
            .map(|t| t.trim())
            .find(|t| !t.is_empty() && *t != name);
        if let Some(number) = number {
            let name = name.trim_end_matches(':');
            out.push(Line {
                spans: vec![text(&format!("{name}: {number}"))],
                ..Line::default()
            });
        }
    }
    out
}

/// Each syllable with its tone, if the reading is pinyin of the word.
fn toned(reading: &str, word: &str) -> Vec<Toned> {
    let han = word
        .chars()
        .filter(|c| !c.is_whitespace() && c.is_alphabetic());
    let Some(tones) = pinyin::tones(reading, han.count()) else {
        return vec![Toned {
            text: reading.into(),
            tone: 0,
        }];
    };
    let mut out = vec![];
    let mut at = 0;
    let mut put = |text: &str, tone| {
        if !text.is_empty() {
            out.push(Toned {
                text: text.into(),
                tone,
            });
        }
    };
    for (range, tone) in tones {
        put(&reading[at..range.start], 0);
        at = range.end;
        put(&reading[range], tone);
    }
    put(&reading[at..], 0);
    out
}

/// Covers what is marked.
fn gap(lines: &mut [Line]) {
    for l in lines {
        let mut out: Vec<Span> = vec![];
        for s in std::mem::take(&mut l.spans) {
            if !s.accent {
                out.push(s);
            } else if !out.last().is_some_and(|l| l.accent) {
                out.push(Span {
                    accent: true,
                    bold: true,
                    ..text("[…]")
                });
            }
        }
        l.spans = out;
    }
}
