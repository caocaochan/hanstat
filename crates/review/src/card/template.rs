//! Fills the templates of Anki: fields, conditions and filters. What comes
//! out is HTML that [`super::html`] reads; styling and scripts are left out.

use super::html::{self, Reader};
use super::*;
use std::collections::HashSet;
use std::fmt::Write;

/// What one side is filled from.
struct Side<'a> {
    kind: &'a Kind,
    note: &'a Note,
    ord: u32,
    place: &'a Place,
    /// The question's HTML, on the answer.
    front: Option<&'a str>,
    out: String,
    /// Fields that are shown, in order.
    used: Vec<usize>,
    front_used: bool,
    /// The field to type: its place, gaps only, accents don't count.
    typed: Option<(usize, bool, bool)>,
}

/// As Anki sees it: breaks and empty lines are nothing.
fn is_empty(field: &str) -> bool {
    let mut rest = field;
    loop {
        rest = rest.trim_start();
        if rest.is_empty() {
            return true;
        }
        let Some((tag, after)) = rest.strip_prefix('<').and_then(|r| r.split_once('>')) else {
            return false;
        };
        let name = tag.trim_matches('/').trim();
        if !name.eq_ignore_ascii_case("br") && !name.eq_ignore_ascii_case("div") {
            return false;
        }
        rest = after;
    }
}

/// Without comments, scripts and styles: nothing in them is shown.
fn shown(template: &str) -> String {
    let mut out = String::with_capacity(template.len().min(4096));
    let mut rest = template;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let is = |t: &str| {
            rest.get(1..=t.len())
                .is_some_and(|n| n.eq_ignore_ascii_case(t))
        };
        let drop = is("!--") || is("script") || is("style");
        let end = if drop {
            html::tag(rest).unwrap_or(rest.len())
        } else {
            1
        };
        if !drop {
            out.push_str(&rest[..end]);
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

/// `漢字[かんじ]`: the text before each reading begins after a space.
pub(super) fn brackets(field: &str, mut each: impl FnMut(&str, &str, &mut String)) -> String {
    let field = field.replace("&nbsp;", " ");
    let mut out = String::with_capacity(field.len());
    let mut rest = field.as_str();
    while let Some(open) = rest.find('[') {
        let Some(close) = rest[open..].find(']').map(|c| c + open) else {
            break;
        };
        let from = rest[..open].rfind([' ', '>']).map_or(0, |i| i + 1);
        let (base, over) = (&rest[from..open], &rest[open + 1..close]);
        if base.is_empty() || over.is_empty() || over.starts_with("sound:") {
            out.push_str(&rest[..=close]);
        } else {
            let before = &rest[..from];
            out.push_str(before.strip_suffix(' ').unwrap_or(before));
            each(base, over, &mut out);
        }
        rest = &rest[close + 1..];
    }
    out.push_str(rest);
    out
}

pub(super) fn furigana(field: &str) -> String {
    brackets(field, |base, over, out| {
        let _ = write!(out, "<ruby>{base}<rt>{over}</rt></ruby>");
    })
}

impl Side<'_> {
    fn field(&self, name: &str) -> Option<usize> {
        self.kind.fields.iter().position(|f| f == name)
    }

    fn special(&self, name: &str) -> Option<String> {
        let decks = &self.place.deck;
        let escape = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;");
        Some(match name {
            "Tags" => escape(&self.note.tags.join(" ")),
            "Type" => escape(&self.kind.name),
            "Deck" => escape(&decks.join("::")),
            "Subdeck" => escape(decks.last().map_or("", String::as_str)),
            "Card" => self
                .kind
                .templates
                .get(if self.kind.cloze { 0 } else { self.ord } as usize)
                .map(|t| escape(&t.name))
                .unwrap_or_default(),
            "CardFlag" => format!("flag{}", self.place.flag),
            "CardID" => String::new(),
            _ => return None,
        })
    }

    fn holds(&self, name: &str) -> bool {
        if name == "FrontSide" {
            return self.front.is_some();
        }
        if let Some(i) = self.field(name) {
            return self.note.fields.get(i).is_some_and(|f| !is_empty(f));
        }
        if self.kind.cloze
            && let Some(n) = name.strip_prefix('c').and_then(|n| n.parse::<u32>().ok())
        {
            return n == self.ord + 1;
        }
        self.special(name).is_some_and(|s| !s.is_empty())
    }

    fn fill(&mut self, template: &str) {
        // Whether each open condition holds.
        let mut open: Vec<bool> = vec![];
        let mut rest = template;
        while let Some(at) = rest.find("{{") {
            let all = open.iter().all(|o| *o);
            if all {
                self.out.push_str(&rest[..at]);
            }
            let Some(end) = rest[at..].find("}}").map(|e| e + at) else {
                rest = &rest[at..];
                break;
            };
            let tag = rest[at + 2..end].trim();
            rest = &rest[end + 2..];
            if let Some(name) = tag.strip_prefix('#') {
                open.push(self.holds(name.trim()));
            } else if let Some(name) = tag.strip_prefix('^') {
                open.push(!self.holds(name.trim()));
            } else if tag.starts_with('/') {
                open.pop();
            } else if all && !tag.starts_with('!') {
                self.put(tag);
            }
        }
        if open.iter().all(|o| *o) {
            self.out.push_str(rest);
        }
    }

    fn put(&mut self, tag: &str) {
        let (filters, name) = tag.rsplit_once(':').unwrap_or(("", tag));
        let name = name.trim();
        if name == "FrontSide" {
            self.front_used = true;
            self.out.push_str(self.front.unwrap_or_default());
            return;
        }
        let filters: Vec<&str> = filters
            .split(':')
            .map(str::trim)
            .filter(|f| !f.is_empty())
            .collect();
        let at = self.field(name);
        let mut text = match at {
            Some(i) => self.note.fields.get(i).cloned().unwrap_or_default(),
            None => self.special(name).unwrap_or_default(),
        };
        if let Some(i) = at
            && !is_empty(&text)
            && !self.used.contains(&i)
        {
            self.used.push(i);
        }
        if filters.contains(&"type") {
            if let Some(i) = at
                && !is_empty(&text)
            {
                self.typed = Some((i, filters.contains(&"cloze"), filters.contains(&"nc")));
                self.out.push_str("<yd-type></yd-type>");
            }
            return;
        }
        let answer = self.front.is_some();
        for f in filters.iter().rev() {
            text = match *f {
                "cloze" => super::cloze::show(&text, self.ord + 1, answer).unwrap_or_default(),
                "cloze-only" => super::cloze::only(&text, self.ord + 1),
                "text" => html::plain(&text)
                    .replace('&', "&amp;")
                    .replace('<', "&lt;"),
                "furigana" => furigana(&text),
                "kanji" => brackets(&text, |base, _, out| out.push_str(base)),
                "kana" => brackets(&text, |_, over, out| out.push_str(over)),
                "hint" if is_empty(&text) => String::new(),
                "hint" => {
                    let title = name.replace('&', "&amp;").replace('"', "&quot;");
                    format!("<yd-hint title=\"{title}\">{text}</yd-hint>")
                }
                f if f.starts_with("tts ") => {
                    let lang = f.split_whitespace().nth(1).unwrap_or_default();
                    let said = html::plain(&text).replace('<', "&lt;");
                    if said.is_empty() {
                        String::new()
                    } else {
                        format!("[anki:tts lang={lang}]{said}[/anki:tts]")
                    }
                }
                _ => text,
            };
        }
        self.out.push_str(&text);
    }
}

fn side<'a>(
    kind: &'a Kind,
    note: &'a Note,
    ord: u32,
    place: &'a Place,
    front: Option<&'a str>,
) -> Side<'a> {
    let at = if kind.cloze { 0 } else { ord as usize };
    let mut side = Side {
        kind,
        note,
        ord,
        place,
        front,
        out: String::new(),
        used: vec![],
        front_used: false,
        typed: None,
    };
    if let Some(t) = kind.templates.get(at) {
        let text = if front.is_some() {
            &t.answer
        } else {
            &t.question
        };
        side.fill(&shown(text));
    }
    side
}

/// The fields a question shows, in its order.
pub(super) fn asks(kind: &Kind, note: &Note, ord: u32) -> Vec<usize> {
    side(kind, note, ord, &Place::default(), None).used
}

pub(super) fn draw(
    files: &dyn Files,
    kind: &Kind,
    note: &Note,
    ord: u32,
    place: &Place,
    to: &mut Drawn,
) {
    let question = side(kind, note, ord, place, None);
    let answer = side(kind, note, ord, place, Some(&question.out));
    let typed = question.typed.or(answer.typed);
    if let Some((i, gaps, loose)) = typed {
        let field = &note.fields[i];
        let text = if gaps {
            super::cloze::only(field, ord + 1)
        } else {
            field.clone()
        };
        let text = html::plain(&text);
        to.loose = loose;
        to.expects = (!text.is_empty()).then_some(text);
    }
    let hidden: HashSet<String> = html::hidden(&kind.css);
    let read = |html: &str, to: &mut Drawn| {
        let mut r = Reader::new(files, note, to);
        r.hidden.clone_from(&hidden);
        r.blocks(html, Style::Body)
    };
    let mut q = read(&question.out, to);
    let mut a = read(&answer.out, to);
    // Typed once: on the answer where its own template says.
    keep_one_type(&mut q, false, to.expects.is_some());
    keep_one_type(&mut a, true, to.expects.is_some());
    for (answer, blocks) in [(false, &mut q), (true, &mut a)] {
        occlude(kind, note, ord, answer, blocks);
        dress(blocks);
    }
    to.play_question = heard(&q);
    to.play_answer = heard(&a);
    if answer.front_used {
        to.play_answer.retain(|s| !to.play_question.contains(s));
    }
    to.question = q;
    to.answer = a;
}

fn keep_one_type(blocks: &mut Vec<Block>, last: bool, any: bool) {
    let all = blocks.iter().filter(|b| **b == Block::Type).count();
    let keep = if last { all } else { 1 };
    let mut n = 0;
    blocks.retain(|b| {
        n += usize::from(*b == Block::Type);
        *b != Block::Type || (any && n == keep)
    });
}

/// Puts what is covered onto the first picture.
fn occlude(kind: &Kind, note: &Note, ord: u32, answer: bool, blocks: &mut [Block]) {
    let first = blocks.iter_mut().find_map(|b| match b {
        Block::Pictures { pictures } => pictures.first_mut(),
        _ => None,
    });
    if let Some(p) = first {
        let wide = if p.width > 0 && p.height > 0 {
            p.width as f32 / p.height as f32
        } else {
            1.0
        };
        let fields = note.fields.iter().filter(|f| f.contains(occlusion::MARK));
        p.masks = fields
            .flat_map(|f| occlusion::masks(f, ord + 1, answer, wide))
            .collect();
    }
    // The add-on Image Occlusion Enhanced lays a drawing over the picture.
    let cover: Vec<String> = kind
        .fields
        .iter()
        .zip(&note.fields)
        .filter(|(name, _)| matches!(name.as_str(), "Question Mask" | "Answer Mask"))
        .flat_map(|(_, field)| crate::media::names(field))
        .collect();
    for b in blocks {
        if let (Block::Pictures { pictures }, false) = (b, cover.is_empty())
            && let Some(at) = pictures.iter().position(|p| cover.contains(&p.name))
            && pictures.len() > 1
        {
            let over = pictures.remove(at);
            pictures[0].over = over.file;
        }
    }
}

/// Not a text to read, but a few words: these stand in the middle.
pub(super) fn short(lines: &[Line]) -> bool {
    let list = lines.iter().any(|l| l.depth > 0 || !l.marker.is_empty());
    let mono = lines.iter().flat_map(|l| &l.spans).any(|s| s.mono);
    !list && !mono && lines.len() <= 4 && lines.iter().all(|l| width(l) <= 90)
}

/// How wide a line is, in Latin letters.
pub(super) fn width(l: &Line) -> usize {
    let text = html::plain_line(l);
    text.chars()
        .map(|c| if c as u32 >= 0x1100 { 2 } else { 1 })
        .sum()
}

/// Gives plain cards a shape: a short question is large and in the middle, a
/// long one is a text to read.
fn dress(blocks: &mut Vec<Block>) {
    // The question stands above the line on both sides.
    let mut above = true;
    let mut first = true;
    // Beside a picture the text is only a caption.
    let mut question = blocks.iter().take_while(|b| !matches!(b, Block::Rule));
    let picture = question.any(|b| matches!(b, Block::Pictures { .. }));
    for b in blocks {
        match b {
            Block::Rule => (above, first) = (false, true),
            Block::Text { style, lines } => {
                let widest = lines.iter().map(width).max().unwrap_or(0);
                if !short(lines) {
                    first = false;
                    continue;
                }
                for l in lines.iter_mut() {
                    l.center = true;
                }
                let spans = lines.iter().flat_map(|l| &l.spans);
                let only_text = spans.clone().all(|s| s.is_text() || s.sound.is_some());
                let spaced = lines.iter().any(|l| html::plain_line(l).contains(' '));
                if first
                    && above
                    && !picture
                    && lines.len() == 1
                    && widest <= 16
                    && only_text
                    && !spaced
                {
                    *b = Block::Word {
                        lines: std::mem::take(lines),
                        reading: vec![],
                        pitch: vec![],
                        sounds: vec![],
                    };
                } else if first && widest <= 60 && lines.len() <= 2 {
                    *style = Style::Lead;
                }
                first = false;
            }
            _ => {}
        }
    }
}
