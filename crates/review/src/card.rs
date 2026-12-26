//! What a card shows, as blocks that each app draws itself in the user's
//! theme. Scripts and the styling of a deck never run; its texts, pictures
//! and sounds are all there.

pub(crate) mod cloze;
pub mod formula;
mod gloss;
mod html;
pub mod occlusion;
pub mod picture;
mod roles;
pub(crate) use roles::title;
mod template;
pub mod typed;

use crate::Result;
use crate::anki::kinds;
use crate::rules::Decks;
use crate::store::{Card, Kind, Look, Note, Role};
use hanstat_dict::gloss::GlossLine;
use hanstat_reading_core::lang::Lang;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub use occlusion::Mask;

fn no(b: &bool) -> bool {
    !*b
}
fn nought<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}

/// Both sides of a card.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Drawn {
    pub lang: Option<Lang>,
    /// Traditional Chinese, for its fonts.
    #[serde(skip_serializing_if = "no")]
    pub traditional: bool,
    pub question: Vec<Block>,
    pub answer: Vec<Block>,
    pub sounds: Vec<Sound>,
    /// What plays by itself, as places in `sounds`.
    pub play_question: Vec<usize>,
    pub play_answer: Vec<usize>,
    /// What to type, see [`typed::compare`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expects: Option<String>,
    /// Accents don't count in it.
    #[serde(skip_serializing_if = "no")]
    pub loose: bool,
    /// Roles were guessed: Check fields can help.
    pub guessed: bool,
    /// Dedicated front-side prompt for standalone Writing cards (`Own::Write`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub writing: Option<WritingPrompt>,
    /// For [`Block::Gloss`]. Apart, as both apps draw these already.
    #[serde(skip)]
    pub glosses: Vec<Vec<GlossLine>>,
}

/// Front-side data for a standalone Writing card (`Own::Write`).
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct WritingPrompt {
    pub word: String,
    pub prefer_ja: bool,
    /// Target characters to draw one at a time (kanji-only for JA kanji+kana words).
    pub targets: Vec<String>,
    /// Clozed sentence broken into literal text and target slots; empty if no sentence.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sentence: Vec<PromptPiece>,
    /// Tone-coloured pinyin / reading syllables.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub reading: Vec<Toned>,
    /// Concise meaning text with occurrences of `word` masked so it never spoils.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub meaning: String,
    /// Word audio indices into [`Drawn::sounds`] for optional replay on the front.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sounds: Vec<usize>,
}

/// One piece of a Writing card's clozed sentence.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum PromptPiece {
    Text {
        text: String,
    },
    /// Blank slot for `targets[index]`, which fills with `ch` as the user completes it.
    Slot {
        index: usize,
        ch: String,
    },
}

/// Breaks a plain-text `sentence` into literal text pieces and target character slots for `word`.
///
/// For Japanese kanji+kana words (e.g. `食べる` -> target `'食'`), okurigana stays
/// visible inline (`[ ＿ ]べる`). Also handles inflected forms where the sentence
/// shares the target kanji prefix (e.g. `食べる` in `パンを食べます` -> `パンを[ ＿ ]べます`),
/// and split/separable words (e.g. `结婚` in `他们结了婚` -> `他们[ ＿ ]了[ ＿ ]`).
pub(crate) fn build_writing_sentence(
    sentence: &str,
    word: &str,
    targets: &[(usize, char)],
) -> Vec<PromptPiece> {
    build_writing_sentence_html(sentence, word, targets)
}

/// HTML-aware version of [`build_writing_sentence`].
///
/// Preserves inline `<b>` / `<strong>` / `<mark>` / highlight spans emitted by book
/// mining (`{cloze-prefix}<b>{cloze-body}</b>{cloze-suffix}`) and Anki decks, so
/// conjugated verbs (Korean `이다` → `<b>이었다</b>`), Traditional/Simplified variants
/// (`中国` → `<b>中國</b>`), separable verbs (`结婚` → `<b>结</b>了<b>婚</b>`), and
/// kana/irregular inflections (`来る` → `<b>きた</b>`) all cloze cleanly instead of
/// dropping the sentence.
pub(crate) fn build_writing_sentence_html(
    raw_html: &str,
    word: &str,
    targets: &[(usize, char)],
) -> Vec<PromptPiece> {
    if raw_html.trim().is_empty() || targets.is_empty() {
        return Vec::new();
    }
    let cleaned_html = if roles::with_reading(raw_html) {
        template::brackets(raw_html, |under, _, out| out.push_str(under))
    } else {
        raw_html.to_owned()
    };
    let sentence_owned = plain(&cleaned_html);
    let sentence = sentence_owned.trim();
    if sentence.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let push_text = |out: &mut Vec<PromptPiece>, s: &str| {
        if s.is_empty() {
            return;
        }
        if let Some(PromptPiece::Text { text }) = out.last_mut() {
            text.push_str(s);
        } else {
            out.push(PromptPiece::Text { text: s.to_owned() });
        }
    };
    let push_all_slots = |out: &mut Vec<PromptPiece>| {
        for (idx, &(_, ch)) in targets.iter().enumerate() {
            out.push(PromptPiece::Slot {
                index: idx,
                ch: ch.to_string(),
            });
        }
    };

    // 1. Exact word match first (handles Chinese multi-char words and Japanese kanji+kana words).
    if !word.is_empty()
        && let Some(pos) = sentence.find(word)
    {
        push_text(&mut out, &sentence[..pos]);
        let mut cursor = 0usize;
        for (idx, &(off, ch)) in targets.iter().enumerate() {
            if off > cursor {
                push_text(&mut out, &word[cursor..off]);
            }
            out.push(PromptPiece::Slot {
                index: idx,
                ch: ch.to_string(),
            });
            cursor = off + ch.len_utf8();
        }
        if cursor < word.len() {
            push_text(&mut out, &word[cursor..]);
        }
        push_text(&mut out, &sentence[pos + word.len()..]);
        return out;
    }

    // 2. Inflected kanji prefix match (e.g. 食べる in パンを食べます).
    let needle: String = targets.iter().map(|&(_, c)| c).collect();
    if !needle.is_empty()
        && let Some(pos) = sentence.find(&needle)
    {
        push_text(&mut out, &sentence[..pos]);
        push_all_slots(&mut out);
        push_text(&mut out, &sentence[pos + needle.len()..]);
        return out;
    }

    // 3. HTML highlight spans (`<b>`, `<strong>`, `<mark>`, or highlight-classed `<span>`).
    if cleaned_html.contains('<') {
        let segs = extract_highlighted_segments(&cleaned_html);
        let hl_count = segs
            .iter()
            .filter(|(t, hl)| *hl && !t.trim().is_empty())
            .count();
        let has_plain = segs.iter().any(|(t, hl)| !*hl && !t.trim().is_empty());
        if hl_count > 0 && has_plain {
            let mut hl_seen = 0usize;
            for (seg_text, hl) in segs {
                if !hl || seg_text.trim().is_empty() {
                    push_text(&mut out, &seg_text);
                    continue;
                }
                if hl_count == targets.len() {
                    let (_, ch) = targets[hl_seen];
                    out.push(PromptPiece::Slot {
                        index: hl_seen,
                        ch: ch.to_string(),
                    });
                } else if hl_seen == 0 {
                    push_all_slots(&mut out);
                } else {
                    push_text(&mut out, "…");
                }
                hl_seen += 1;
            }
            if out.iter().any(|p| matches!(p, PromptPiece::Slot { .. })) {
                return out;
            }
            out.clear();
        }
    }

    // 4. Split/separable character match in plain text (e.g. 结婚 in 他们结了婚).
    if targets.len() >= 2
        && let Some(positions) = find_split_targets(sentence, targets, 4)
    {
        let mut cursor = 0usize;
        for (idx, (byte_pos, ch)) in positions.into_iter().enumerate() {
            if byte_pos > cursor {
                push_text(&mut out, &sentence[cursor..byte_pos]);
            }
            out.push(PromptPiece::Slot {
                index: idx,
                ch: ch.to_string(),
            });
            cursor = byte_pos + ch.len_utf8();
        }
        if cursor < sentence.len() {
            push_text(&mut out, &sentence[cursor..]);
        }
        return out;
    }

    // 5. Non-spoiling fallback: if none of the target characters appear in the
    // sentence (e.g. kana-only sentence for a kanji word, or un-bolded variant),
    // keep the sentence visible beside the blank slots instead of dropping it.
    if targets.iter().all(|&(_, c)| !sentence.contains(c)) {
        push_all_slots(&mut out);
        push_text(&mut out, " · ");
        push_text(&mut out, sentence);
        return out;
    }

    Vec::new()
}

/// Walks an HTML fragment and splits visible text into `(text, highlighted)` segments,
/// treating `<b>`, `<strong>`, `<mark>`, and highlight-classed spans as highlighted.
fn extract_highlighted_segments(html: &str) -> Vec<(String, bool)> {
    use ego_tree::NodeRef;
    use scraper::{Html, Node};

    fn is_highlight(e: &scraper::node::Element) -> bool {
        if matches!(e.name(), "b" | "strong" | "mark") {
            return true;
        }
        e.classes().any(|c| {
            let low = c.to_ascii_lowercase();
            low.contains("highlight")
                || low.contains("target")
                || low.contains("cloze")
                || low == "bold"
        })
    }

    fn walk(node: NodeRef<Node>, hl: bool, out: &mut Vec<(String, bool)>, depth: usize) {
        if depth > 64 {
            return;
        }
        for child in node.children() {
            match child.value() {
                Node::Text(t) => {
                    let s = t.replace('\u{a0}', " ");
                    if s.is_empty() {
                        continue;
                    }
                    if let Some((last, last_hl)) = out.last_mut()
                        && *last_hl == hl
                    {
                        last.push_str(&s);
                    } else {
                        out.push((s, hl));
                    }
                }
                Node::Element(e) => match e.name() {
                    "script" | "style" | "rt" | "rp" | "template" => {}
                    "br" => {
                        if let Some((last, last_hl)) = out.last_mut()
                            && !*last_hl
                        {
                            last.push(' ');
                        } else {
                            out.push((" ".to_owned(), false));
                        }
                    }
                    _ => walk(child, hl || is_highlight(e), out, depth + 1),
                },
                _ => {}
            }
        }
    }

    let doc = Html::parse_fragment(html);
    let mut out = Vec::new();
    walk(*doc.root_element(), false, &mut out, 0);
    // Trim leading/trailing whitespace on outer plain segments.
    if let Some((first, false)) = out.first_mut() {
        *first = first.trim_start().to_owned();
    }
    if let Some((last, false)) = out.last_mut() {
        *last = last.trim_end().to_owned();
    }
    out.retain(|(s, _)| !s.is_empty());
    out
}

/// Finds `targets` appearing in order inside `sentence` with at most `max_gap`
/// characters between consecutive target characters (for separable verbs like 结了婚).
fn find_split_targets(
    sentence: &str,
    targets: &[(usize, char)],
    max_gap: usize,
) -> Option<Vec<(usize, char)>> {
    let chars: Vec<(usize, char)> = sentence.char_indices().collect();
    let first_ch = targets.first()?.1;
    for (start_idx, &(start_byte, ch)) in chars.iter().enumerate() {
        if ch != first_ch {
            continue;
        }
        let mut found = Vec::with_capacity(targets.len());
        found.push((start_byte, ch));
        let mut prev_idx = start_idx;
        let mut ok = true;
        for &(_, want) in &targets[1..] {
            let search_end = (prev_idx + 1 + max_gap + 1).min(chars.len());
            if let Some(rel) = chars[prev_idx + 1..search_end]
                .iter()
                .position(|&(_, c)| c == want)
            {
                let hit_idx = prev_idx + 1 + rel;
                found.push(chars[hit_idx]);
                prev_idx = hit_idx;
            } else {
                ok = false;
                break;
            }
        }
        if ok {
            return Some(found);
        }
    }
    None
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Block {
    /// The word itself, large, with what belongs beside it.
    Word {
        lines: Vec<Line>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        reading: Vec<Toned>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        pitch: Vec<Pitch>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        sounds: Vec<usize>,
    },
    Text {
        style: Style,
        lines: Vec<Line>,
    },
    Pictures {
        pictures: Vec<Picture>,
    },
    /// Beside each other if there is room, else the pictures come first.
    Split {
        blocks: Vec<Block>,
        pictures: Vec<Picture>,
    },
    /// Several examples, one at a time.
    Pages {
        pages: Vec<Page>,
    },
    /// In a row, each opens below it.
    Folds {
        folds: Vec<Fold>,
    },
    Gloss {
        title: String,
        at: usize,
    },
    Table {
        rows: Vec<Vec<Cell>>,
    },
    /// Where the user types the answer; on the answer, what they typed.
    Type,
    Rule,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Style {
    /// What the word means.
    Lead,
    #[default]
    Body,
    /// In the reader's font for the card's language.
    Sentence,
    /// Translations, where it is from.
    Quiet,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Line {
    pub spans: Vec<Span>,
    #[serde(skip_serializing_if = "nought")]
    pub depth: u32,
    /// "1." or "•".
    #[serde(skip_serializing_if = "String::is_empty")]
    pub marker: String,
    #[serde(skip_serializing_if = "no")]
    pub center: bool,
}

/// Text with one look, or one thing inside a line.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Span {
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ruby: Option<String>,
    #[serde(skip_serializing_if = "no")]
    pub bold: bool,
    #[serde(skip_serializing_if = "no")]
    pub italic: bool,
    #[serde(skip_serializing_if = "no")]
    pub underline: bool,
    #[serde(skip_serializing_if = "no")]
    pub strike: bool,
    #[serde(skip_serializing_if = "no")]
    pub sup: bool,
    #[serde(skip_serializing_if = "no")]
    pub sub: bool,
    #[serde(skip_serializing_if = "no")]
    pub small: bool,
    #[serde(skip_serializing_if = "no")]
    pub mono: bool,
    #[serde(skip_serializing_if = "no")]
    pub muted: bool,
    /// The accent colour: the word asked for, a gap.
    #[serde(skip_serializing_if = "no")]
    pub accent: bool,
    /// Only `http` and `https`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub formula: Option<Formula>,
    /// A small one inside the text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picture: Option<Box<Picture>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sound: Option<usize>,
}

impl Span {
    fn is_text(&self) -> bool {
        self.formula.is_none() && self.picture.is_none() && self.sound.is_none()
    }
    fn alike(&self, o: &Span) -> bool {
        self.is_text()
            && o.is_text()
            && self.ruby.is_none()
            && o.ruby.is_none()
            && Span {
                text: String::new(),
                ..self.clone()
            } == Span {
                text: String::new(),
                ..o.clone()
            }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Formula {
    /// For [`formula::draw`], and shown if that fails.
    pub tex: String,
    /// On a line of its own.
    #[serde(skip_serializing_if = "no")]
    pub display: bool,
}

/// A syllable of the reading with its tone (1 to 5), 0 without one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Toned {
    pub text: String,
    #[serde(skip_serializing_if = "nought")]
    pub tone: u8,
}

/// Japanese pitch: high or low for each mora.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Pitch {
    pub high: Vec<bool>,
    /// Whether a particle after it is high.
    pub after: bool,
    /// Where it falls, 0 if nowhere.
    pub falls: u8,
    /// `heiban` and so on, for its colour.
    pub name: &'static str,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Picture {
    /// As the deck calls it.
    pub name: String,
    /// None: missing, or on the web, which cards never load from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<PathBuf>,
    /// `svg` is drawn by [`picture::svg`].
    pub ending: String,
    /// 0 if unknown.
    pub width: u32,
    pub height: u32,
    /// Not to be seen before a click.
    #[serde(skip_serializing_if = "no")]
    pub blurred: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub masks: Vec<Mask>,
    /// Drawn over it, of the same shape (Image Occlusion Enhanced).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub over: Option<PathBuf>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Sound {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<PathBuf>,
    /// Read aloud instead of a file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub say: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lang: Option<String>,
    /// Opens in the system's player.
    #[serde(skip_serializing_if = "no")]
    pub video: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Page {
    /// When it was made, in milliseconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<i64>,
    pub blocks: Vec<Block>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Fold {
    pub title: String,
    /// Beside the title, such as a number.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// Empty: there is nothing more to open.
    pub blocks: Vec<Block>,
    #[serde(skip_serializing_if = "no")]
    pub open: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Cell {
    pub lines: Vec<Line>,
    #[serde(skip_serializing_if = "no")]
    pub head: bool,
    /// How many columns it is wide.
    pub wide: u32,
}

/// Finds files by the names a deck uses.
pub(crate) trait Files {
    fn file(&self, name: &str) -> Option<(PathBuf, String)>;
}

pub(crate) struct Stored<'a> {
    pub db: &'a Connection,
    pub dir: &'a Path,
    pub note: &'a Note,
    pub kind: &'a Kind,
}

impl Files for Stored<'_> {
    fn file(&self, name: &str) -> Option<(PathBuf, String)> {
        let of = |name: &str| -> Option<&str> {
            let own = self.note.media.get(name).map(String::as_str);
            own.or_else(|| self.kind.original["media"][name].as_str())
        };
        let hash = of(name).or_else(|| of(&crate::media::unquoted(name)?))?;
        let stored = crate::media::find(self.db, hash).ok()??;
        let path = stored.path(self.dir);
        let whole = path.metadata().is_ok_and(|m| m.len() == stored.size);
        whole.then_some((path, stored.ending))
    }
}

/// What a template may name beside the fields.
#[derive(Clone, Debug, Default)]
pub struct Place {
    /// With its parents, outermost first.
    pub deck: Vec<String>,
    pub flag: u8,
    /// What the user wants the deck to ask.
    pub ask: Option<Side>,
}

impl Place {
    pub fn of(decks: &Decks, card: &Card) -> Self {
        let mut deck: Vec<String> = decks.path(card.deck).map(|d| d.name.clone()).collect();
        deck.reverse();
        Self {
            deck,
            flag: card.flag,
            ask: decks.ask(card.deck),
        }
    }
}

/// What the question shows, if the user chose it for the deck.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Word,
    Both,
    Sentence,
    Audio,
}

impl Side {
    pub const ALL: [(Self, &str); 4] = [
        (Self::Word, "Word"),
        (Self::Both, "Word + sentence"),
        (Self::Sentence, "Sentence"),
        (Self::Audio, "Audio"),
    ];

    /// Only the first card of a note that asks for a word: others are the
    /// other way round, or have a cloze.
    fn for_card(self, kind: &Kind, note: &Note, ord: u32) -> Option<Self> {
        let filled = |role: Role| {
            let fields = kind.roles.iter().zip(&note.fields);
            fields
                .filter(|(r, _)| **r == role)
                .any(|(_, f)| f.contains("[sound:") || !crate::search::plain(f).is_empty())
        };
        if ord > 0 || kind.cloze || !filled(Role::Word) {
            return None;
        }
        // Two sides without anything else stay as they are.
        let there = match self {
            Self::Word => filled(Role::Meaning),
            Self::Both | Self::Sentence => filled(Role::Sentence),
            Self::Audio => filled(Role::WordAudio) || filled(Role::SentenceAudio),
        };
        there.then_some(self)
    }
}

/// Whether card `ord` has a question, as Anki sees it.
pub(crate) fn shows(kind: &Kind, note: &Note, ord: u32) -> bool {
    if kind.id == crate::own::Own::Write.id() {
        return ord == 0
            && note
                .fields
                .first()
                .is_some_and(|f| !crate::search::plain(f).is_empty());
    }
    !template::asks(kind, note, ord).is_empty()
}

/// Slow enough (0.1 to 5 ms) to do ahead, off the UI thread.
pub fn draw(
    db: &Connection,
    media: &Path,
    kind: &Kind,
    note: &Note,
    ord: u32,
    place: &Place,
) -> Result<Drawn> {
    let files = Stored {
        db,
        dir: media,
        note,
        kind,
    };
    Ok(draw_with(&files, kind, note, ord, place))
}

pub(crate) fn draw_with(
    files: &dyn Files,
    kind: &Kind,
    note: &Note,
    ord: u32,
    place: &Place,
) -> Drawn {
    let mut to = Drawn {
        lang: note.lang,
        ..Drawn::default()
    };
    let by_roles = match kind.look {
        Look::Fields => true,
        Look::Template => false,
        Look::Auto => fits(kind),
    };
    let ask = place.ask.and_then(|s| s.for_card(kind, note, ord));
    if by_roles || ask.is_some() {
        roles::draw(files, kind, note, ord, ask, &mut to);
    } else {
        template::draw(files, kind, note, ord, place, &mut to);
        // It builds its content with a script.
        let empty = |b: &[Block]| b.iter().all(|b| matches!(b, Block::Rule));
        if kind.look == Look::Auto && empty(&to.question) && !kind.cloze {
            to = Drawn {
                lang: note.lang,
                ..Drawn::default()
            };
            roles::draw(files, kind, note, ord, None, &mut to);
            to.guessed = true;
        }
    }
    if kind.look == Look::Auto && by_roles && kinds::known(&kind.fields, &kind.original).is_none() {
        to.guessed = true;
    }
    to.traditional = to.lang == Some(Lang::Zh) && traditional(note);
    to
}

/// More characters that only traditional Chinese has than only simplified.
fn traditional(note: &Note) -> bool {
    let tables = &*hanstat_reading_core::script::TABLES;
    let chars = note.fields.iter().flat_map(|f| f.chars().take(200));
    let more: i32 = chars
        .filter(|c| !c.is_ascii())
        .take(400)
        .map(|c| {
            i32::from(tables.trad_only.contains(&c)) - i32::from(tables.simp_only.contains(&c))
        })
        .sum();
    more > 0
}

/// How wide the widest of these lines is, in heights of its letters.
pub fn ems(lines: &[Line]) -> f32 {
    let line = |l: &Line| l.spans.iter().map(|s| text_ems([s.text.as_str()])).sum();
    lines.iter().map(line).fold(1.0, f32::max)
}

/// The same for plain lines.
pub fn text_ems<'a>(lines: impl IntoIterator<Item = &'a str>) -> f32 {
    let of = |c: char| match c {
        '\u{1100}'.. => 1.0,
        'i' | 'l' | 'j' | 'I' | '.' | ',' | '\'' | ' ' => 0.3,
        'A'..='Z' | 'm' | 'w' => 0.72,
        _ => 0.56,
    };
    lines
        .into_iter()
        .map(|l| l.chars().map(of).sum())
        .fold(0.0, f32::max)
}

/// How large a word is written where `room` is free: on one line, or on two
/// if it would get small.
pub fn word_size(ems: f32, room: f32, question: bool) -> f32 {
    let (most, least) = if question {
        (112.0, 56.0)
    } else {
        (62.0, 40.0)
    };
    let one = room / (ems + 0.1);
    let size = if one >= least {
        one
    } else {
        (room / (ems * 0.55 + 0.6)).min(least)
    };
    size.clamp(22.0, most)
}

/// Whether the fields tell enough to lay the card out by them: a note type we
/// know, or one for words, whatever its template looks like.
fn fits(kind: &Kind) -> bool {
    use kinds::Known;
    match kinds::known(&kind.fields, &kind.original) {
        Some(Known::Anki) => return false,
        Some(_) => return true,
        None => {}
    }
    let typed = |t: &crate::store::Template| t.question.contains("{{type:");
    if kind.cloze || kind.templates.iter().any(typed) {
        return false;
    }
    let sure = kinds::by_name(&kind.fields);
    let telling = [
        Role::Reading,
        Role::Furigana,
        Role::Meaning,
        Role::Sentence,
        Role::Translation,
        Role::WordAudio,
    ];
    let mut found: Vec<Role> = sure.into_iter().filter(|r| telling.contains(r)).collect();
    found.sort_by_key(|r| *r as u8);
    found.dedup();
    kind.roles.contains(&Role::Word) && found.len() >= 2
}

/// The sounds that play by themselves: those on sight, each once.
fn heard(blocks: &[Block]) -> Vec<usize> {
    let mut out = vec![];
    let mut put = |more: &[usize]| {
        for s in more {
            if !out.contains(s) {
                out.push(*s);
            }
        }
    };
    let of = |lines: &[Line]| -> Vec<usize> {
        let spans = lines.iter().flat_map(|l| &l.spans);
        spans.filter_map(|s| s.sound).collect()
    };
    for b in blocks {
        match b {
            Block::Word { sounds, lines, .. } => {
                put(&of(lines));
                put(sounds);
            }
            Block::Text { lines, .. } => put(&of(lines)),
            Block::Split { blocks, .. } => put(&heard(blocks)),
            Block::Pages { pages } => put(&pages.first().map_or(vec![], |p| heard(&p.blocks))),
            Block::Table { rows } => {
                for c in rows.iter().flatten() {
                    put(&of(&c.lines));
                }
            }
            _ => {}
        }
    }
    out
}

/// Plain text of a field: for lists, for reading aloud, for typing.
pub fn plain(field: &str) -> String {
    html::plain(field)
}

/// The same on one line of a list: `漢字[かんじ]` as its text or, for a field
/// that holds a reading, as the reading, and formulas without their marks.
pub fn short(field: &str, reading: bool) -> String {
    let kana = |c: char| matches!(c, '\u{3040}'..='\u{30ff}');
    let text = template::brackets(field, |base, over, out| {
        if !over.chars().all(kana) {
            // `brackets` took the space before it away.
            let gap = if out.is_empty() { "" } else { " " };
            out.push_str(&format!("{gap}{base}[{over}]"));
        } else {
            out.push_str(if reading { over } else { base });
        }
    });
    let marks = [
        r"\(", r"\)", r"\[", r"\]", "[$$]", "[/$$]", "[$]", "[/$]", "[latex]", "[/latex]",
    ];
    let mut text = plain(&text);
    for mark in marks {
        text = text.replace(mark, "");
    }
    text
}

#[cfg(test)]
#[path = "card_tests.rs"]
mod tests;
