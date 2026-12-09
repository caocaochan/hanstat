//! Anki cards from the popup: each entry's **+** adds a note for its word
//! through AnkiConnect ([`hanstat::anki_connect`]), filled from the entry,
//! the book's sentence and the book's title by templates per field
//! (Yomitan's markers, such as `{expression}` and `{sentence}`). The button is
//! greyed out when the word is already in Anki.
//!
//! Nothing here runs on the UI thread but channel sends and a map lookup: a
//! worker thread builds the notes and talks to Anki. When a popup opens, its
//! entries are checked there (duplicates) while the popup shows at once; the
//! buttons follow a frame or so later.

use super::popup::Spot;
use super::tts::CardVoice;
use super::tts::duchinese::CardAudio as DuCardAudio;
use hanstat::anki_connect::{self, CanAdd, Client, Note};
use hanstat::dict::lookup::{DictInfo, Group, Lookup};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

/// One language's notes: where they go and how they are filled.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CardProfile {
    pub deck: String,
    /// The note type.
    pub model: String,
    /// Its fields in order, each with its template.
    pub fields: Vec<(String, String)>,
    /// Space-separated.
    pub tags: String,
    /// A duplicate is a note of any type with the same first field, not only
    /// of this type.
    pub check_all_models: bool,
}

impl Default for CardProfile {
    fn default() -> Self {
        CardProfile {
            deck: String::new(),
            model: String::new(),
            fields: Vec::new(),
            tags: "hanstat".to_owned(),
            check_all_models: false,
        }
    }
}

impl CardProfile {
    /// A deck and note type are chosen, and the first field has a template.
    pub fn ready(&self) -> bool {
        !self.deck.is_empty()
            && !self.model.is_empty()
            && self
                .fields
                .first()
                .is_some_and(|(_, t)| !t.trim().is_empty())
    }

    /// Empty sentence-audio fields get `{sentence-audio}`.
    fn add_sentence_audio(&mut self) {
        for (i, (name, t)) in self.fields.iter_mut().enumerate() {
            if t.trim().is_empty() && default_template(name, i == 0) == "{sentence-audio}" {
                *t = "{sentence-audio}".to_owned();
            }
        }
    }
}

/// How cards are made: kept in the reader's settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CardSettings {
    /// Show the **+** button in the popup.
    pub enabled: bool,
    /// AnkiConnect's address and API key (empty: none).
    pub url: String,
    pub key: String,
    /// Chinese notes. Their keys stay at the top level, where every note's
    /// were before Korean had a profile of its own.
    #[serde(flatten)]
    pub chinese: CardProfile,
    /// Korean notes.
    pub korean: CardProfile,
    /// Settings from before [`Self::korean`]: the Korean deck, with Chinese's
    /// note type and fields. Moved there by [`Self::split_korean`].
    #[serde(skip_serializing_if = "String::is_empty")]
    pub korean_deck: String,
    /// Empty sentence-audio fields (Lapis' SentenceAudio) were given
    /// `{sentence-audio}` once, when hanstat learnt to make audio.
    pub sentence_audio_set: bool,
}

impl Default for CardSettings {
    fn default() -> Self {
        CardSettings {
            enabled: true,
            url: anki_connect::DEFAULT_URL.to_owned(),
            key: String::new(),
            chinese: CardProfile::default(),
            korean: CardProfile::default(),
            korean_deck: String::new(),
            sentence_audio_set: false,
        }
    }
}

impl CardSettings {
    /// Settings saved before cards had audio: their empty sentence-audio
    /// fields get `{sentence-audio}` (once). True if anything changed.
    pub fn add_sentence_audio(&mut self) -> bool {
        if self.sentence_audio_set {
            return false;
        }
        self.sentence_audio_set = true;
        self.chinese.add_sentence_audio();
        self.korean.add_sentence_audio();
        true
    }

    /// Settings saved when Korean shared Chinese's note type: the Korean
    /// profile becomes a copy of the Chinese one with the Korean deck, so
    /// cards come out as before (once). True if anything changed.
    pub fn split_korean(&mut self) -> bool {
        if self.korean_deck.is_empty() {
            return false;
        }
        if self.korean == CardProfile::default() {
            let deck = std::mem::take(&mut self.korean_deck);
            self.korean = CardProfile {
                // The same deck as Chinese wasn't allowed: Korean wasn't set up.
                deck: if deck == self.chinese.deck {
                    String::new()
                } else {
                    deck
                },
                ..self.chinese.clone()
            };
        } else {
            self.korean_deck.clear();
        }
        true
    }

    pub fn profile(&self, korean: bool) -> &CardProfile {
        if korean { &self.korean } else { &self.chinese }
    }

    pub fn profile_mut(&mut self, korean: bool) -> &mut CardProfile {
        if korean {
            &mut self.korean
        } else {
            &mut self.chinese
        }
    }

    /// The language's deck and note type are chosen, and its first field has
    /// a template.
    pub fn ready(&self, korean: bool) -> bool {
        self.profile(korean).ready()
    }
}

/// The markers a field's template can hold, with what they become.
pub const MARKERS: &[(&str, &str)] = &[
    ("{expression}", "The word, as the dictionary writes it"),
    (
        "{expression-simplified}",
        "The word in Simplified characters: as a dictionary names that form, else converted (OpenCC)",
    ),
    (
        "{expression-traditional}",
        "The word in Traditional characters: as a dictionary names that form, else converted (OpenCC)",
    ),
    ("{reading}", "Pinyin for Chinese, IPA for Korean"),
    ("{main-definition}", "The first dictionary's definitions"),
    ("{glossary}", "Every dictionary's definitions"),
    (
        "{glossary-first}",
        "The first dictionary's definitions (as {main-definition})",
    ),
    ("{sentence}", "The book's sentence, the word in bold"),
    ("{cloze-prefix}", "The sentence before the word"),
    ("{cloze-body}", "The word as the book writes it"),
    ("{cloze-suffix}", "The sentence after the word"),
    ("{document-title}", "The book's title"),
    ("{frequencies}", "The frequency lists' ranks, as a list"),
    (
        "{frequency-harmonic-rank}",
        "Combined frequency rank for sorting (harmonic mean rounded down). Words without a rank get 9999999 so they sort last in ascending order.",
    ),
    (
        "{single-frequency-NAME}",
        "One frequency list's rank (empty if it has none), NAME as listed below for each installed list",
    ),
    (
        "{audio}",
        "The word, said by the read-aloud voice (empty with none set up)",
    ),
    (
        "{sentence-audio}",
        "The sentence, from downloaded DuChinese audio or the read-aloud voice (empty with none set up)",
    ),
    ("{screenshot}", "Empty: 夜读 takes no screenshots"),
    (
        "{popup-selection-text}",
        "Empty: 夜读 has no text selection",
    ),
];

/// The default templates (Yomitan's, as set up for Lapis), by field name.
const DEFAULTS: &[(&str, &str)] = &[
    ("Expression", "{expression}"),
    ("ExpressionReading", "{reading}"),
    ("ExpressionAudio", "{audio}"),
    ("SelectionText", "{popup-selection-text}"),
    ("MainDefinition", "{main-definition}"),
    (
        "Sentence",
        "{cloze-prefix}<b>{cloze-body}</b>{cloze-suffix}",
    ),
    ("Picture", "{screenshot}"),
    ("Glossary", "{glossary}"),
    ("Frequency", "{frequencies}"),
    ("FreqSort", "{frequency-harmonic-rank}"),
    ("MiscInfo", "{document-title}"),
];

/// A template for a field, guessed from its name (Lapis, Yomitan's usual
/// note types and plain ones); the first field gets the word if nothing fits.
pub fn default_template(field: &str, first: bool) -> String {
    if let Some((_, t)) = DEFAULTS.iter().find(|(f, _)| f.eq_ignore_ascii_case(field)) {
        return (*t).to_owned();
    }
    let f: String = field
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    let t = match f.as_str() {
        "simplified" => "{expression-simplified}",
        "traditional" => "{expression-traditional}",
        "word" | "term" | "vocab" | "vocabulary" | "hanzi" | "front" | "key" | "targetword" => {
            "{expression}"
        }
        "reading" | "pinyin" | "wordreading" => "{reading}",
        "definition" | "meaning" | "meanings" | "english" | "back" | "gloss" => "{main-definition}",
        "definitions" | "glossaries" => "{glossary}",
        "example" | "examplesentence" | "context" => {
            "{cloze-prefix}<b>{cloze-body}</b>{cloze-suffix}"
        }
        "sentenceaudio" | "exampleaudio" => "{sentence-audio}",
        "audio" | "wordaudio" | "expressionaudio" | "vocabaudio" => "{audio}",
        "frequencysort" => "{frequency-harmonic-rank}",
        "frequencies" => "{frequencies}",
        "source" | "book" => "{document-title}",
        _ if first => "{expression}",
        _ => "",
    };
    t.to_owned()
}

/// The sentence a word was found in: its characters and where the word
/// starts among them.
#[derive(Clone, Debug, PartialEq)]
pub struct Sentence {
    pub text: Vec<char>,
    pub at: usize,
}

/// Characters that end a sentence.
pub(super) fn ends(c: char) -> bool {
    matches!(c, '。' | '！' | '？' | '!' | '?' | '；' | ';' | '．')
}

/// Closing quotes and brackets: after a sentence's end, still its own.
pub(super) fn closer(c: char) -> bool {
    matches!(
        c,
        '」' | '』' | '”' | '’' | '）' | ')' | '》' | '】' | '〉' | '"' | '\''
    )
}

/// End of a punctuation run, including closing quotes. Korean Western
/// punctuation requires a space or block boundary after the run.
pub(super) fn sentence_end(chars: &[char], at: usize, korean: bool) -> Option<usize> {
    let c = chars[at];
    let western = korean && matches!(c, '.' | '?' | '!');
    if !ends(c) && !western {
        return None;
    }
    let end = at
        + 1
        + chars[at + 1..]
            .iter()
            .take_while(|&&c| ends(c) || closer(c) || (korean && c == '.'))
            .count();
    (!western
        || chars
            .get(end)
            .is_none_or(|c| c.is_whitespace() || *c == '\0'))
    .then_some(end)
}

fn pair(open: char) -> Option<char> {
    Some(match open {
        '「' => '」',
        '『' => '』',
        '“' => '”',
        '‘' => '’',
        '（' => '）',
        '(' => ')',
        '《' => '》',
        '【' => '】',
        '〈' => '〉',
        _ => return None,
    })
}

/// The longest sentence kept on either side of the word.
const SIDE: usize = 150;

/// The sentence around `src` in a chapter's characters (blocks end at `\0`).
pub fn sentence_around(chars: &[char], src: usize, korean: bool) -> Option<Sentence> {
    if src >= chars.len() {
        return None;
    }
    let block = |c: char| c == '\0' || c == '\n';
    let mut start = src;
    while start > 0 && src - start < SIDE {
        let c = chars[start - 1];
        if block(c)
            || if korean {
                sentence_end(chars, start - 1, true).is_some_and(|end| end <= src)
            } else {
                ends(c)
            }
        {
            break;
        }
        start -= 1;
    }
    // The last sentence's closing quotes.
    while start < src && closer(chars[start]) {
        start += 1;
    }
    let mut end = src;
    while end < chars.len() && end - src < SIDE {
        let c = chars[end];
        if block(c) {
            break;
        }
        if let Some(boundary) = sentence_end(chars, end, korean) {
            end = boundary;
            break;
        }
        end += 1;
    }
    sentence_from_range(chars, start..end, src)
}

pub(super) fn sentence_in_chapter(ch: &super::tree::Chapter, src: usize) -> Option<Sentence> {
    if let Some(ranges) = &ch.korean_sentences {
        let index = super::tts::sentence_at(ranges, src as u32);
        if let Some(range) = ranges.get(index).filter(|r| r.contains(&(src as u32))) {
            return sentence_from_range(&ch.chars, range.start as usize..range.end as usize, src);
        }
    }
    sentence_around(&ch.chars, src, ch.korean)
}

fn sentence_from_range(
    chars: &[char],
    range: std::ops::Range<usize>,
    src: usize,
) -> Option<Sentence> {
    let start = range.start.max(src.saturating_sub(SIDE));
    let end = range.end.min(src + SIDE);
    let mut text = chars[start..end].to_vec();
    let mut at = src - start;
    let lead = text
        .iter()
        .take(at)
        .take_while(|c| c.is_whitespace())
        .count();
    text.drain(..lead);
    at -= lead;
    while text.len() > at + 1 && text.last().is_some_and(|c| c.is_whitespace()) {
        text.pop();
    }
    // Quotes: a quote opened before the word and not closed in the sentence
    // starts it (what came before is outside the quote); one closed after the
    // word and not opened in the sentence ends it.
    if let Some(i) = (0..at)
        .rev()
        .find(|&i| pair(text[i]).is_some_and(|close| !text[i + 1..].contains(&close)))
    {
        text.drain(..=i);
        at -= i + 1;
    }
    if let Some(i) = (at + 1..text.len()).find(|&i| {
        let c = text[i];
        closer(c) && !matches!(c, '"' | '\'') && !text[..i].iter().any(|&o| pair(o) == Some(c))
    }) {
        text.truncate(i);
    }
    Some(Sentence { text, at })
}

/// What a card is made from: a popup entry (`group` of `lookup`) and where
/// its word was found.
#[derive(Clone)]
pub struct Source {
    pub lookup: Arc<Lookup>,
    pub group: usize,
    /// On the page: its sentence (none for words looked up in a popup).
    pub sentence: Option<Arc<Sentence>>,
    /// On the page: where the word was found (for native DuChinese sentence audio).
    pub spot: Option<Spot>,
    /// For a word no dictionary has: what the user typed for it.
    pub typed: Option<Typed>,
}

/// The reading and definition the user typed in the popup for a word no
/// dictionary has (either may be empty).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Typed {
    pub reading: String,
    pub definition: String,
}

/// Typed text for a field: escaped, its lines kept.
fn typed_html(s: &str) -> String {
    esc(s.trim()).replace("\r\n", "\n").replace('\n', "<br>")
}

/// Words are told apart by headword and reading (hashed: looking one up
/// while drawing allocates nothing).
pub type Key = (bool, u64);

pub fn key_of(g: &Group) -> Key {
    let (h, r) = (g.headword.as_bytes(), g.reading.as_bytes());
    let n = h.len() + 1 + r.len();
    let mut buf = [0u8; 256];
    let mut heap = Vec::new();
    let b: &mut [u8] = if n <= buf.len() {
        &mut buf[..n]
    } else {
        heap.resize(n, 0);
        &mut heap
    };
    b[..h.len()].copy_from_slice(h);
    b[h.len()] = 0;
    b[h.len() + 1..].copy_from_slice(r);
    (g.is_korean(), hanstat::dict::xxh64::xxh64(b, 0))
}

/// What the book and dictionaries say, for filling templates.
struct Fill<'a> {
    g: &'a Group,
    /// What the user typed, for a word no dictionary has.
    typed: Option<&'a Typed>,
    sentence: Option<&'a Sentence>,
    titles: &'a [String],
    book: &'a str,
    audio: &'a Audio,
}

/// The word's and the sentence's audio as fields hold them
/// (`[sound:name]`), empty when there is none.
#[derive(Clone, Debug, Default)]
pub struct Audio {
    pub word: String,
    pub sentence: String,
}

/// Templates (in field order) use the word's audio, the sentence's.
fn wants_audio(p: &CardProfile) -> (bool, bool) {
    let has = |m: &str| p.fields.iter().any(|(_, t)| t.contains(m));
    (has("{audio}"), has("{sentence-audio}"))
}

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    hanstat::dict::sc::escape(s, &mut o);
    o
}

/// A glossary's HTML for Anki: lookup links become plain text (they lead
/// nowhere there) and images go (their files are the dictionary's).
fn for_anki(html: &str) -> String {
    static LINK: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r#"<a href="[^"]*""#).unwrap());
    static IMG: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r#"<img [^>]*>"#).unwrap());
    let s = LINK.replace_all(html, "<span");
    let s = s.replace("</a>", "</span>");
    IMG.replace_all(&s, "").into_owned()
}

/// A frequency list's name in `{single-frequency-NAME}`: its title in lower
/// case, each run of other characters than letters and digits one `-`
/// (Danmei: `danmei`).
pub fn freq_marker_name(title: &str) -> String {
    let mut out = String::with_capacity(title.len());
    for c in title.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}

const SINGLE_FREQ: &str = "single-frequency-";

impl Fill<'_> {
    /// The word in Simplified and in Traditional characters: as the first
    /// dictionary naming that form writes it, else converted with OpenCC's
    /// tables (Korean: the headword).
    fn scripts(&self) -> (String, String) {
        let h = &self.g.headword;
        if self.g.is_korean() {
            return (h.clone(), h.clone());
        }
        let named = |pick: fn(&hanstat::dict::forms::Scripts) -> &Option<String>| {
            self.g
                .parts
                .iter()
                .flat_map(|p| &p.glossaries)
                .find_map(|gl| pick(&gl.scripts).clone())
        };
        let simp = named(|s| &s.simplified).unwrap_or_else(|| hanstat::script::fold_t2s(h));
        let trad = named(|s| &s.traditional).unwrap_or_else(|| hanstat::script::fold_s2t(h));
        (simp, trad)
    }

    /// `{single-frequency-NAME}`: that list's ranks for the word (empty
    /// without one); `None` when no list loaded has that name.
    fn single_frequency(&self, name: &str) -> Option<String> {
        let name = name.to_lowercase();
        let dict = self
            .titles
            .iter()
            .position(|t| freq_marker_name(t) == name)?;
        Some(
            self.g
                .freqs
                .iter()
                .find(|b| b.dict == dict)
                .map_or_else(String::new, |b| {
                    let v: Vec<&str> = b.values.iter().map(|v| v.display.as_str()).collect();
                    esc(&v.join(", "))
                }),
        )
    }

    /// The glossaries as Yomitan writes `{glossary}`: each with its
    /// dictionary's name (and tags) in front, several as a numbered list.
    fn glossary(&self, first_only: bool) -> String {
        let mut items = Vec::new();
        let parts = if first_only {
            &self.g.parts[..self.g.parts.len().min(1)]
        } else {
            &self.g.parts[..]
        };
        for p in parts {
            let title = self.titles.get(p.dict).map_or("", String::as_str);
            for gl in &p.glossaries {
                let Ok(json) = &gl.json else { continue };
                let mut body = String::new();
                if hanstat::dict::sc::glossary(json, &mut body).is_err() {
                    continue;
                }
                let tags: Vec<&str> = gl
                    .def_tags
                    .split_whitespace()
                    .chain(gl.term_tags.split_whitespace())
                    .chain(std::iter::once(title).filter(|t| !t.is_empty()))
                    .collect();
                items.push((
                    title,
                    format!(
                        "<i>({})</i> <span>{}</span>",
                        esc(&tags.join(", ")),
                        for_anki(&body)
                    ),
                ));
            }
        }
        if items.is_empty() {
            return String::new();
        }
        let mut out = String::from(r#"<div style="text-align: left;" class="yomitan-glossary">"#);
        if items.len() == 1 {
            out.push_str(&format!(
                r#"<div data-dictionary="{}">{}</div>"#,
                esc(items[0].0),
                items[0].1
            ));
        } else {
            out.push_str("<ol>");
            for (t, h) in &items {
                out.push_str(&format!(r#"<li data-dictionary="{}">{h}</li>"#, esc(t)));
            }
            out.push_str("</ol>");
        }
        out.push_str("</div>");
        out
    }

    /// (before, word, after) as the book writes them.
    fn cloze(&self) -> (String, String, String) {
        match self.sentence {
            Some(s) => {
                let at = s.at.min(s.text.len());
                let end = (at + self.g.matched).min(s.text.len());
                (
                    s.text[..at].iter().collect(),
                    s.text[at..end].iter().collect(),
                    s.text[end..].iter().collect(),
                )
            }
            None => (String::new(), String::new(), String::new()),
        }
    }

    fn marker(&self, m: &str) -> Option<String> {
        Some(match m {
            "expression" => esc(&self.g.headword),
            "expression-simplified" => esc(&self.scripts().0),
            "expression-traditional" => esc(&self.scripts().1),
            "reading" if self.g.is_unlisted() => {
                self.typed.map_or(String::new(), |t| typed_html(&t.reading))
            }
            "glossary" | "glossary-first" | "main-definition" if self.g.is_unlisted() => self
                .typed
                .map_or(String::new(), |t| typed_html(&t.definition)),
            "reading" if self.g.is_korean() => esc(&self.g.pron.join(" ")),
            "reading" if self.g.reading != self.g.headword => esc(&self.g.reading),
            "reading" => String::new(),
            "glossary" => self.glossary(false),
            "glossary-first" | "main-definition" => self.glossary(true),
            "sentence" => {
                let (a, b, c) = self.cloze();
                if b.is_empty() {
                    String::new()
                } else {
                    format!("{}<b>{}</b>{}", esc(&a), esc(&b), esc(&c))
                }
            }
            "cloze-prefix" => esc(&self.cloze().0),
            "cloze-body" => esc(&self.cloze().1),
            "cloze-suffix" => esc(&self.cloze().2),
            "document-title" => esc(self.book),
            // Nothing in a book to fill them with: empty, not the marker.
            "audio" => self.audio.word.clone(),
            "sentence-audio" => self.audio.sentence.clone(),
            "screenshot" | "popup-selection-text" => String::new(),
            "frequencies" => {
                let items: Vec<String> = self
                    .g
                    .freqs
                    .iter()
                    .filter(|b| !b.values.is_empty())
                    .map(|b| {
                        let v: Vec<&str> = b.values.iter().map(|v| v.display.as_str()).collect();
                        format!(
                            "<li>{}: {}</li>",
                            esc(self.titles.get(b.dict).map_or("", String::as_str)),
                            esc(&v.join(", "))
                        )
                    })
                    .collect();
                if items.is_empty() {
                    String::new()
                } else {
                    format!(r#"<ul style="text-align: left;">{}</ul>"#, items.concat())
                }
            }
            "frequency-harmonic-rank" => {
                let ranks: Vec<f64> = self
                    .g
                    .freqs
                    .iter()
                    .filter_map(|b| b.values.first())
                    .filter(|v| v.value > 0)
                    .map(|v| v.value as f64)
                    .collect();
                if ranks.is_empty() {
                    "9999999".into()
                } else {
                    let h = ranks.len() as f64 / ranks.iter().map(|r| 1.0 / r).sum::<f64>();
                    (h.floor() as i64).to_string()
                }
            }
            _ => {
                return m
                    .strip_prefix(SINGLE_FREQ)
                    .and_then(|n| self.single_frequency(n));
            }
        })
    }

    /// `template` with its markers filled; unknown ones stay as written.
    fn apply(&self, template: &str) -> String {
        let mut out = String::with_capacity(template.len());
        let mut rest = template;
        while let Some(i) = rest.find('{') {
            out.push_str(&rest[..i]);
            let after = &rest[i + 1..];
            match after.find('}') {
                Some(j) if !after[..j].contains('{') => {
                    match self.marker(&after[..j]) {
                        Some(v) => out.push_str(&v),
                        None => out.push_str(&rest[i..i + j + 2]),
                    }
                    rest = &after[j + 1..];
                }
                _ => {
                    out.push('{');
                    rest = after;
                }
            }
        }
        out.push_str(rest);
        out
    }
}

/// The note for `src`; `first_only`: just its first field (enough for
/// Anki's duplicate check, and cheaper).
fn note(
    cfg: &CardSettings,
    src: &Source,
    titles: &[String],
    book: &str,
    first_only: bool,
    audio: &Audio,
) -> Option<Note> {
    let g = src.lookup.groups.get(src.group)?;
    let f = Fill {
        g,
        typed: src.typed.as_ref(),
        sentence: src.sentence.as_deref(),
        titles,
        book,
        audio,
    };
    let p = cfg.profile(g.is_korean());
    let n = if first_only { 1 } else { p.fields.len() };
    Some(Note {
        deck: p.deck.clone(),
        model: p.model.clone(),
        fields: p
            .fields
            .iter()
            .take(n)
            .map(|(name, t)| (name.clone(), f.apply(t)))
            .collect(),
        tags: p.tags.split_whitespace().map(str::to_owned).collect(),
        check_all_models: p.check_all_models,
    })
}

/// The fields of `src`'s note as the settings would fill them (no audio).
#[cfg(test)]
pub fn note_fields(cfg: &CardSettings, src: &Source, book: &str) -> Vec<(String, String)> {
    note(cfg, src, &[], book, false, &Audio::default()).map_or_else(Vec::new, |n| n.fields)
}

/// Where a word stands with Anki.
#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    /// Being checked (or not yet).
    Checking,
    CanAdd,
    /// Already in Anki: the button is greyed out.
    Duplicate,
    Adding,
    /// Added in this session: the note's id.
    Added(i64),
    /// Added, but without (some of) its audio: why.
    AddedWithout(i64, String),
    /// Anki couldn't be asked, or said no (the reason).
    Failed(String),
}

/// What the setup window lists.
#[derive(Clone, Debug, Default)]
pub struct Lists {
    pub version: u64,
    pub decks: Vec<String>,
    pub models: Vec<String>,
}

enum Job {
    Check {
        cfg: Arc<CardSettings>,
        generation: u64,
        level: usize,
        lookup: Arc<Lookup>,
        sentence: Option<Arc<Sentence>>,
        titles: Arc<Vec<String>>,
        book: Arc<str>,
    },
    Add {
        cfg: Arc<CardSettings>,
        generation: u64,
        src: Source,
        titles: Arc<Vec<String>>,
        book: Arc<str>,
        /// Who says the word and the sentence (`None`: no voice set up).
        voice: Option<Arc<CardVoice>>,
        /// Native DuChinese chapter audio for sentences, when downloaded.
        du_audio: Option<Arc<DuCardAudio>>,
    },
    Browse {
        cfg: Arc<CardSettings>,
        id: i64,
    },
    Lists {
        cfg: Arc<CardSettings>,
    },
    Fields {
        cfg: Arc<CardSettings>,
        model: String,
    },
}

enum Answer {
    /// What a check found.
    Checked(u64, Vec<(Key, Status)>),
    /// How an add went.
    AddResult(u64, Key, Status),
    Lists(Result<Lists, String>),
    Fields(String, Result<Vec<String>, String>),
    Browsed(Result<(), String>),
}

type ClientSlot = Option<((String, String), Client)>;

/// The client for `cfg`'s address and key (made again when they change).
fn client_for<'a>(slot: &'a mut ClientSlot, cfg: &CardSettings) -> &'a Client {
    let k = (cfg.url.clone(), cfg.key.clone());
    if slot.as_ref().is_none_or(|(ck, _)| *ck != k) {
        *slot = Some((k.clone(), Client::new(&cfg.url, Some(&cfg.key))));
    }
    &slot.as_ref().unwrap().1
}

fn worker(rx: Receiver<Job>, tx: Sender<Answer>, repaint: Arc<dyn Fn() + Send + Sync>) {
    let mut client: ClientSlot = None;
    while let Ok(first) = rx.recv() {
        // Checks for a popup since replaced are dropped: only the latest per
        // popup level is answered.
        let mut jobs = vec![first];
        jobs.extend(rx.try_iter());
        let mut latest: HashMap<usize, usize> = HashMap::new();
        for (i, j) in jobs.iter().enumerate() {
            if let Job::Check { level, .. } = j {
                latest.insert(*level, i);
            }
        }
        for (i, job) in jobs.into_iter().enumerate() {
            let answer = match job {
                Job::Check {
                    cfg,
                    generation,
                    level,
                    lookup,
                    sentence,
                    titles,
                    book,
                } => {
                    if latest.get(&level) != Some(&i) {
                        continue;
                    }
                    let mut keys = Vec::new();
                    let mut notes = Vec::new();
                    for group in 0..lookup.groups.len() {
                        if !cfg.ready(lookup.groups[group].is_korean()) {
                            continue;
                        }
                        let s = Source {
                            lookup: lookup.clone(),
                            group,
                            sentence: sentence.clone(),
                            spot: None,
                            typed: None,
                        };
                        if let Some(n) = note(&cfg, &s, &titles, &book, true, &Audio::default()) {
                            keys.push(key_of(&lookup.groups[group]));
                            notes.push(n);
                        }
                    }
                    let st = match client_for(&mut client, &cfg).can_add(&notes) {
                        Ok(r) => keys
                            .into_iter()
                            .zip(r)
                            .map(|(k, c)| {
                                (
                                    k,
                                    match c {
                                        CanAdd::Yes => Status::CanAdd,
                                        CanAdd::Duplicate => Status::Duplicate,
                                        CanAdd::No(e) => Status::Failed(e),
                                    },
                                )
                            })
                            .collect(),
                        Err(e) => keys
                            .into_iter()
                            .map(|k| (k, Status::Failed(e.clone())))
                            .collect(),
                    };
                    Answer::Checked(generation, st)
                }
                Job::Add {
                    cfg,
                    generation,
                    src,
                    titles,
                    book,
                    voice,
                    du_audio,
                } => {
                    // On a thread of its own: making audio can take seconds
                    // (the local voice may have to load), and the popup's
                    // checks must not wait for it.
                    let (tx, repaint) = (tx.clone(), repaint.clone());
                    let _ = std::thread::Builder::new()
                        .name("anki-add".into())
                        .spawn(move || {
                            let client = Client::new(&cfg.url, Some(&cfg.key));
                            let a = add_note(
                                &client,
                                &cfg,
                                &src,
                                &titles,
                                &book,
                                voice.as_deref(),
                                du_audio.as_deref(),
                            );
                            if let Some((k, st)) = a {
                                let _ = tx.send(Answer::AddResult(generation, k, st));
                                repaint();
                            }
                        });
                    continue;
                }
                Job::Browse { cfg, id } => {
                    Answer::Browsed(client_for(&mut client, &cfg).gui_browse(&format!("nid:{id}")))
                }
                Job::Lists { cfg } => {
                    let c = client_for(&mut client, &cfg);
                    Answer::Lists((|| {
                        Ok(Lists {
                            version: c.version()?,
                            decks: c.deck_names()?,
                            models: c.model_names()?,
                        })
                    })())
                }
                Job::Fields { cfg, model } => {
                    let r = client_for(&mut client, &cfg).model_field_names(&model);
                    Answer::Fields(model, r)
                }
            };
            if tx.send(answer).is_err() {
                return;
            }
            repaint();
        }
    }
}

/// Make the note for `src` (its audio first, stored in Anki's media) and
/// add it: the word's key and how it went.
fn add_note(
    client: &Client,
    cfg: &CardSettings,
    src: &Source,
    titles: &[String],
    book: &str,
    voice: Option<&CardVoice>,
    du_audio: Option<&DuCardAudio>,
) -> Option<(Key, Status)> {
    let g = src.lookup.groups.get(src.group)?;
    let k = key_of(g);
    let (want_word, want_sentence) = wants_audio(cfg.profile(g.is_korean()));
    let mut audio = Audio::default();
    let mut missing: Vec<String> = Vec::new();
    let sentence: String = src
        .sentence
        .as_ref()
        .map(|s| s.text.iter().collect())
        .unwrap_or_default();
    let sound = |text: &str, what: &str, missing: &mut Vec<String>| -> String {
        let Some(v) = voice else {
            return String::new();
        };
        let made = v
            .clip(text)
            .and_then(|path| client.store_media(&v.media_name(text), &path));
        match made {
            Ok(name) => format!("[sound:{name}]"),
            Err(e) => {
                missing.push(format!("{what}: {e}"));
                String::new()
            }
        }
    };
    if want_word {
        audio.word = sound(&g.headword, "The word's audio", &mut missing);
    }
    let has_sentence = !sentence.trim().is_empty();
    let mut du_failed = false;
    if want_sentence && has_sentence {
        if let (Some(du), Some(spot)) = (du_audio, src.spot) {
            let sent_range = src.sentence.as_ref().map(|s| {
                let start = spot.src.saturating_sub(s.at as u32);
                start..start.saturating_add(s.text.len() as u32)
            });
            match du.clip(spot.spine, spot.src, sent_range) {
                Ok(Some(clip)) => match client.store_media(&clip.media_name, clip.path.as_ref()) {
                    Ok(name) => audio.sentence = format!("[sound:{name}]"),
                    Err(e) => {
                        missing.push(format!("The sentence's audio: {e}"));
                        du_failed = true;
                    }
                },
                Ok(None) => {}
                Err(e) => {
                    missing.push(format!("The sentence's audio: {e}"));
                    du_failed = true;
                }
            }
        }
        if audio.sentence.is_empty() && !du_failed {
            audio.sentence = sound(&sentence, "The sentence's audio", &mut missing);
        }
    }
    if voice.is_none() {
        let missed_word = want_word;
        let missed_sentence =
            want_sentence && has_sentence && audio.sentence.is_empty() && !du_failed;
        if missed_word && !missed_sentence && !audio.sentence.is_empty() {
            missing.push(
                "No read-aloud voice is set up (Read aloud), so the note has no word audio".into(),
            );
        } else if missed_word || missed_sentence {
            missing.push(
                "No read-aloud voice is set up (Read aloud), so the note has no audio".into(),
            );
        }
    }
    let n = note(cfg, src, titles, book, false, &audio)?;
    let st = match client.add_note(&n) {
        Ok(id) if missing.is_empty() => Status::Added(id),
        Ok(id) => Status::AddedWithout(id, missing.join("\n")),
        Err(e) if e.contains("duplicate") => Status::Duplicate,
        Err(e) => Status::Failed(e),
    };
    Some((k, st))
}

/// The popup's side: statuses by word, and the worker.
pub struct Cards {
    jobs: Sender<Job>,
    answers: Receiver<Answer>,
    pub cfg: Arc<CardSettings>,
    /// Bumped when the settings change: answers for older ones are dropped.
    generation: u64,
    statuses: HashMap<Key, Status>,
    titles: Arc<Vec<String>>,
    /// The frequency lists loaded: (`{single-frequency-NAME}`, title).
    freq_markers: Vec<(String, String)>,
    pub book: Arc<str>,
    /// The setup window.
    pub setup_open: bool,
    /// It shows the Korean profile, not the Chinese one.
    pub setup_korean: bool,
    /// Answers for the setup window.
    pub lists: Option<Result<Lists, String>>,
    pub fields_of: Option<(String, Result<Vec<String>, String>)>,
    /// The last error from opening a note in Anki's browser.
    pub browse_error: Option<String>,
    /// Who says cards' audio: read aloud's voice, set by the reader.
    pub voice: Option<Arc<CardVoice>>,
    /// Native DuChinese sentence audio for the open book, when downloaded.
    pub du_audio: Option<Arc<DuCardAudio>>,
    /// The words being added, by key, and those added since last asked.
    adding: HashMap<Key, String>,
    added: Vec<String>,
    /// The last card asked to be added (tests).
    #[cfg(test)]
    pub last_add: Option<Source>,
}

impl Cards {
    pub fn new(repaint: Arc<dyn Fn() + Send + Sync>) -> Cards {
        let (jobs, jobs_rx) = channel();
        let (answers_tx, answers) = channel();
        let _ = std::thread::Builder::new()
            .name("anki-cards".into())
            .spawn(move || worker(jobs_rx, answers_tx, repaint));
        Cards {
            jobs,
            answers,
            cfg: Arc::new(CardSettings::default()),
            generation: 0,
            statuses: HashMap::new(),
            titles: Arc::new(Vec::new()),
            freq_markers: Vec::new(),
            book: Arc::from(""),
            setup_open: false,
            setup_korean: false,
            lists: None,
            fields_of: None,
            browse_error: None,
            voice: None,
            du_audio: None,
            adding: HashMap::new(),
            added: Vec::new(),
            #[cfg(test)]
            last_add: None,
        }
    }

    /// The words added to Anki since last asked.
    pub fn take_added(&mut self) -> Vec<String> {
        std::mem::take(&mut self.added)
    }

    /// The **+** shows in the popup.
    pub fn shown(&self) -> bool {
        self.cfg.enabled
    }

    /// Settings as now: `true` if they changed (the words are checked again).
    pub fn set_settings(&mut self, s: &CardSettings) -> bool {
        if *self.cfg == *s {
            return false;
        }
        self.cfg = Arc::new(s.clone());
        self.generation += 1;
        self.statuses.clear();
        true
    }

    pub fn set_dicts(&mut self, dicts: &[DictInfo]) {
        self.titles = Arc::new(dicts.iter().map(|d| d.title.clone()).collect());
        self.freq_markers = dicts
            .iter()
            .filter(|d| d.has_freq)
            .map(|d| {
                let m = format!("{{{SINGLE_FREQ}{}}}", freq_marker_name(&d.title));
                (m, d.title.clone())
            })
            .collect();
    }

    /// The markers the setup window offers: [`MARKERS`], with one
    /// `{single-frequency-NAME}` per frequency list loaded.
    fn markers(&self) -> Vec<(String, String)> {
        let mut out = Vec::with_capacity(MARKERS.len() + self.freq_markers.len());
        for (m, what) in MARKERS {
            out.push(((*m).to_owned(), (*what).to_owned()));
            if *m == "{single-frequency-NAME}" {
                out.extend(self.freq_markers.iter().map(|(m, t)| {
                    (
                        m.clone(),
                        format!("{t}'s rank for the word (empty if it has none)"),
                    )
                }));
            }
        }
        out
    }

    pub fn status(&self, g: &Group) -> Option<&Status> {
        self.statuses.get(&key_of(g))
    }

    /// Show `g` as `s`, whatever Anki says (tests).
    #[cfg(test)]
    pub fn set_status(&mut self, g: &Group, s: Status) {
        self.statuses.insert(key_of(g), s);
    }

    /// Check the entries of popup `level` (a channel send; Anki answers on
    /// the worker).
    pub fn check(&mut self, level: usize, lookup: &Arc<Lookup>, sentence: Option<&Arc<Sentence>>) {
        if !self.cfg.enabled || !lookup.groups.iter().any(|g| self.cfg.ready(g.is_korean())) {
            return;
        }
        for g in lookup
            .groups
            .iter()
            .filter(|g| self.cfg.ready(g.is_korean()))
        {
            self.statuses.entry(key_of(g)).or_insert(Status::Checking);
        }
        let _ = self.jobs.send(Job::Check {
            cfg: self.cfg.clone(),
            generation: self.generation,
            level,
            lookup: lookup.clone(),
            sentence: sentence.cloned(),
            titles: self.titles.clone(),
            book: self.book.clone(),
        });
    }

    pub fn add(&mut self, src: Source) {
        let Some(g) = src.lookup.groups.get(src.group) else {
            return;
        };
        let key = key_of(g);
        if !self.cfg.enabled || !self.cfg.ready(key.0) || self.adding.contains_key(&key) {
            return;
        }
        self.statuses.insert(key, Status::Adding);
        self.adding.insert(key, g.headword.to_string());
        #[cfg(test)]
        {
            self.last_add = Some(src.clone());
        }
        let _ = self.jobs.send(Job::Add {
            cfg: self.cfg.clone(),
            generation: self.generation,
            src,
            titles: self.titles.clone(),
            book: self.book.clone(),
            voice: self.voice.clone(),
            du_audio: self.du_audio.clone(),
        });
    }

    /// The language's fields' templates ask for audio.
    pub fn wants_audio(&self, korean: bool) -> bool {
        let (w, s) = wants_audio(self.cfg.profile(korean));
        w || s
    }

    /// The language's fields' templates ask for word audio (`{audio}`).
    pub fn wants_word_audio(&self, korean: bool) -> bool {
        wants_audio(self.cfg.profile(korean)).0
    }

    pub fn browse(&mut self, id: i64) {
        self.browse_error = None;
        let _ = self.jobs.send(Job::Browse {
            cfg: self.cfg.clone(),
            id,
        });
    }

    /// Ask for the decks and note types (and the shown profile's type's
    /// fields).
    pub fn refresh_lists(&mut self, s: &CardSettings) {
        let cfg = Arc::new(s.clone());
        self.lists = None;
        let _ = self.jobs.send(Job::Lists { cfg: cfg.clone() });
        let model = &s.profile(self.setup_korean).model;
        if !model.is_empty() {
            self.ask_fields(s, model.clone());
        }
    }

    pub fn ask_fields(&mut self, s: &CardSettings, model: String) {
        self.fields_of = None;
        let _ = self.jobs.send(Job::Fields {
            cfg: Arc::new(s.clone()),
            model,
        });
    }

    /// Take in the worker's answers (every frame).
    pub fn poll(&mut self) {
        while let Ok(a) = self.answers.try_recv() {
            match a {
                Answer::Checked(generation, st) if generation == self.generation => {
                    for (k, s) in st {
                        // A check never overrides an add under way or done
                        // (it may have been asked before the click).
                        if !matches!(
                            self.statuses.get(&k),
                            Some(Status::Adding | Status::Added(_) | Status::AddedWithout(..))
                        ) {
                            self.statuses.insert(k, s);
                        }
                    }
                }
                Answer::AddResult(generation, k, s) => {
                    if let Some(w) = self.adding.remove(&k)
                        && !k.0
                        && matches!(s, Status::Added(_) | Status::AddedWithout(..))
                    {
                        self.added.push(w);
                    }
                    if generation == self.generation {
                        self.statuses.insert(k, s);
                    }
                }
                Answer::Checked(..) => {}
                Answer::Lists(r) => self.lists = Some(r),
                Answer::Fields(m, r) => self.fields_of = Some((m, r)),
                Answer::Browsed(r) => self.browse_error = r.err(),
            }
        }
    }

    /// The setup window; returns whether the settings changed.
    pub fn window(&mut self, ctx: &eframe::egui::Context, s: &mut CardSettings) -> bool {
        use eframe::egui::{self, RichText};
        if !self.setup_open {
            return false;
        }
        let before = s.clone();
        let markers = self.markers();
        // Fields arrived for a note type: each profile of that type gets its
        // list, templates kept for fields of the same name, guessed for the
        // others.
        if let Some((m, Ok(names))) = &self.fields_of {
            for korean in [false, true] {
                let p = s.profile_mut(korean);
                if p.model == *m {
                    sync_fields(p, names);
                }
            }
        }
        let mut open = self.setup_open;
        let mut refresh = false;
        let mut model_changed = false;
        let mut copy = false;
        let mut tab = self.setup_korean;
        let bounds = crate::palette::popup_bounds(ctx);
        let max_inner = crate::palette::popup_max_inner(ctx, bounds);
        crate::palette::popup_window(ctx, "Anki cards")
            .open(&mut open)
            .collapsible(false)
            .default_width(620.0_f32.min(max_inner.x))
            .default_height((max_inner.y * 0.85).min(640.0))
            .show(ctx, |ui| {
                let faint = ui.visuals().weak_text_color();
                let red = ui.visuals().error_fg_color;
                ui.label(
                    RichText::new(
                        "Click + in the dictionary popup to add a note for the word. \
                         Anki must be running with AnkiConnect (2055492159) or a compatible add-on installed. \
                         The + is greyed out when the word is already in Anki.",
                    )
                    .color(faint),
                );
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    match &self.lists {
                        None => {
                            crate::palette::spinner(ui);
                            ui.label("Asking Anki…");
                        }
                        Some(Ok(l)) => {
                            ui.label(format!("Connected to AnkiConnect (API {})", l.version));
                        }
                        Some(Err(e)) => {
                            ui.label(RichText::new(e).color(red));
                        }
                    }
                    if ui.button("Refresh").on_hover_text("Ask Anki again for its decks and note types (after changing the address or key)").clicked() {
                        refresh = true;
                    }
                });
                if let Some(e) = &self.browse_error {
                    ui.label(RichText::new(format!("Anki browser: {e}")).color(red));
                }
                ui.checkbox(&mut s.enabled, "Show the + button in the popup");
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    for (korean, name) in [(false, "Chinese"), (true, "Korean")] {
                        let mark = if s.ready(korean) { "" } else { " (not set up)" };
                        ui.selectable_value(&mut tab, korean, format!("{name}{mark}"))
                            .on_hover_text(format!("The deck, note type and fields of {name} words' notes"));
                    }
                });
                ui.add_space(4.0);
                let (this, other) = if tab { ("Korean", "Chinese") } else { ("Chinese", "Korean") };
                let other_set = !s.profile(!tab).model.is_empty();
                let p = s.profile_mut(tab);
                let lists = self.lists.as_ref().and_then(|l| l.as_ref().ok());
                egui::Grid::new("anki-cards").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                    ui.label("Deck");
                    choose(ui, &format!("anki-deck-{this}"), &mut p.deck, lists.map(|l| &l.decks[..]));
                    ui.end_row();
                    ui.label("Note type");
                    let m = p.model.clone();
                    choose(ui, &format!("anki-model-{this}"), &mut p.model, lists.map(|l| &l.models[..]));
                    if p.model != m {
                        model_changed = true;
                    }
                    ui.end_row();
                    ui.label("Tags");
                    ui.add(egui::TextEdit::singleline(&mut p.tags).desired_width(300.0))
                        .on_hover_text("Separated by spaces");
                    ui.end_row();
                    ui.label("Duplicates");
                    ui.checkbox(&mut p.check_all_models, "Notes of every type count")
                        .on_hover_text(
                            "A word is already in Anki when a note's first field is the same. Off: only notes of this \
                             type count, as in Yomitan.",
                        );
                    ui.end_row();
                });
                if p.model.is_empty() && other_set
                    && ui.button(format!("Copy from {other}"))
                        .on_hover_text(format!("The {other} note type, fields and tags (not the deck)"))
                        .clicked()
                {
                    copy = true;
                }
                ui.add_space(6.0);
                ui.label(RichText::new("Fields").strong());
                match &self.fields_of {
                    Some((m, Err(e))) if *m == p.model => {
                        ui.label(RichText::new(e).color(red));
                    }
                    None if !p.model.is_empty() && p.fields.is_empty() => {
                        crate::palette::spinner(ui);
                    }
                    _ => {}
                }
                if p.model.is_empty() {
                    ui.label(RichText::new("Choose a note type.").color(faint));
                }
                egui::Grid::new(format!("anki-fields-{this}")).num_columns(3).spacing([10.0, 4.0]).striped(true).show(ui, |ui| {
                    for (i, (name, t)) in p.fields.iter_mut().enumerate() {
                        let l = ui.label(name.as_str());
                        if i == 0 {
                            l.on_hover_text("The first field: what Anki compares to find duplicates");
                        }
                        ui.add_sized([340.0, ui.spacing().interact_size.y], egui::TextEdit::singleline(t));
                        ui.menu_button("+", |ui| {
                            // The general {single-frequency-NAME} is no marker itself.
                            for (m, what) in markers.iter().filter(|(m, _)| !m.ends_with("-NAME}")) {
                                if ui.button(m).on_hover_text(what).clicked() {
                                    t.push_str(m);
                                    ui.close();
                                }
                            }
                        })
                        .response
                        .on_hover_text("Insert a marker");
                        ui.end_row();
                    }
                });
                if !p.fields.is_empty() && p.fields[0].1.trim().is_empty() {
                    ui.label(RichText::new("The first field needs a template: Anki won't add a note with it empty.").color(red));
                }
                egui::CollapsingHeader::new("Markers").show(ui, |ui| {
                    for (m, what) in &markers {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(m).monospace());
                            ui.label(RichText::new(what).color(faint));
                        });
                    }
                });
                egui::CollapsingHeader::new("Connection").show(ui, |ui| {
                    egui::Grid::new("anki-conn").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                        ui.label("Address");
                        ui.add(egui::TextEdit::singleline(&mut s.url).desired_width(260.0));
                        ui.end_row();
                        ui.label("API key");
                        ui.add(egui::TextEdit::singleline(&mut s.key).password(true).desired_width(260.0))
                            .on_hover_text("Only if one is set in AnkiConnect's config");
                        ui.end_row();
                    });
                });
            });
        self.setup_open = open;
        let tab_changed = tab != self.setup_korean;
        self.setup_korean = tab;
        if copy {
            let from = s.profile(!tab).clone();
            let p = s.profile_mut(tab);
            *p = CardProfile {
                deck: std::mem::take(&mut p.deck),
                ..from
            };
        }
        let model = s.profile(tab).model.clone();
        if model_changed && !model.is_empty() {
            s.profile_mut(tab).fields.clear();
            self.ask_fields(s, model);
        } else if tab_changed
            && !model.is_empty()
            && self.fields_of.as_ref().is_none_or(|(m, _)| *m != model)
        {
            self.ask_fields(s, model);
        }
        // Asked again on Refresh only: not on every key typed in the address.
        if refresh {
            self.refresh_lists(s);
        }
        // First time: a likely deck and note type. A Korean deck is left to
        // the user to choose.
        let mut picked = None;
        if let Some(Ok(l)) = &self.lists {
            let (c, k) = (&mut s.chinese, &mut s.korean);
            if c.model.is_empty()
                && let Some(m) = l.models.iter().find(|m| *m == "Lapis Chinese")
            {
                c.model = m.clone();
                picked = Some(false);
            }
            if c.deck.is_empty()
                && let Some(deck) = l
                    .decks
                    .iter()
                    .filter(|d| **d != k.deck)
                    .min_by_key(|d| *d == "Default")
            {
                c.deck.clone_from(deck);
            }
            if k.model.is_empty()
                && let Some(m) = l
                    .models
                    .iter()
                    .find(|m| m.to_lowercase().contains("korean"))
            {
                k.model = m.clone();
                picked = Some(true);
            }
        }
        // Only the shown profile's fields are asked for: the other's are on
        // switching to it.
        if picked.is_some() {
            let model = s.profile(tab).model.clone();
            if self.fields_of.as_ref().is_none_or(|(m, _)| *m != model) {
                self.ask_fields(s, model);
            }
        }
        *s != before
    }

    /// Open the setup window (and ask Anki for its lists).
    pub fn open_setup(&mut self) {
        let korean = self.setup_korean;
        self.open_setup_for(korean);
    }

    /// Open the setup window on the language's profile.
    pub fn open_setup_for(&mut self, korean: bool) {
        let was_open = self.setup_open;
        self.setup_open = true;
        self.setup_korean = korean;
        let cfg = self.cfg.clone();
        if !was_open {
            self.refresh_lists(&cfg);
        } else {
            let model = cfg.profile(korean).model.clone();
            if !model.is_empty() && self.fields_of.as_ref().is_none_or(|(m, _)| *m != model) {
                self.ask_fields(&cfg, model);
            }
        }
    }
}

/// `p`'s fields as note type's `names`: templates kept for fields of the
/// same name, guessed for the others.
fn sync_fields(p: &mut CardProfile, names: &[String]) {
    let names_now: Vec<&String> = p.fields.iter().map(|(n, _)| n).collect();
    if names_now == names.iter().collect::<Vec<_>>() {
        return;
    }
    p.fields = names
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let t = p
                .fields
                .iter()
                .find(|(f, _)| f == n)
                .map_or_else(|| default_template(n, i == 0), |(_, t)| t.clone());
            (n.clone(), t)
        })
        .collect();
}

/// A combo box of `names` (or a text box while they aren't known).
fn choose(ui: &mut eframe::egui::Ui, id: &str, value: &mut String, names: Option<&[String]>) {
    use eframe::egui;
    match names {
        Some(names) => {
            let shown = if value.is_empty() {
                "Choose…"
            } else {
                value.as_str()
            }
            .to_owned();
            egui::ComboBox::from_id_salt(id)
                .selected_text(shown)
                .width(300.0)
                .height(400.0)
                .show_ui(ui, |ui| {
                    for n in names {
                        ui.selectable_value(value, n.clone(), n);
                    }
                });
        }
        None => {
            ui.add(egui::TextEdit::singleline(value).desired_width(300.0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hanstat::dict::lookup::{FreqBadge, Gloss, Part};
    use hanstat::dict::store::Freq;

    fn s(text: &str, word: &str) -> (String, String) {
        let c: Vec<char> = text.chars().collect();
        let w: Vec<char> = word.chars().collect();
        let src = (0..c.len()).find(|&i| c[i..].starts_with(&w)).unwrap();
        let s = sentence_around(&c, src, false).unwrap();
        let t: String = s.text.iter().collect();
        let at: String = s.text[s.at..].iter().take(w.len()).collect();
        (t, at)
    }

    #[test]
    fn sentences() {
        let text =
            "他走了。若是平常的话，这时候我应该要为了明天而养精蓄锐，准备上床睡觉了。\0下一段";
        assert_eq!(
            s(text, "养精蓄锐").0,
            "若是平常的话，这时候我应该要为了明天而养精蓄锐，准备上床睡觉了。"
        );
        assert_eq!(s(text, "养精蓄锐").1, "养精蓄锐");
        assert_eq!(s(text, "下一").0, "下一段");
        // Quotes: a whole quoted sentence keeps its quotes; a closing quote
        // after the end goes with it.
        let q = "　　「你说什么？」他问。\0";
        assert_eq!(s(q, "什么").0, "「你说什么？」");
        assert_eq!(s(q, "他问").0, "他问。");
        // A quote opened earlier and not closed here goes.
        let q = "「我想，明天再说吧。你呢？」";
        assert_eq!(s(q, "明天").0, "我想，明天再说吧。");
        assert_eq!(s(q, "明天").1, "明天");
        // A quote closed later and not opened here goes.
        assert_eq!(s("「我想。明天再说吧」他说", "明天").0, "明天再说吧");
    }

    fn group() -> Group {
        Group {
            headword: "养精蓄锐".into(),
            reading: "yǎng jīng xù ruì".into(),
            matched: 4,
            gap: 0,
            picked: None,
            folded: false,
            trace: Vec::new(),
            pron: Vec::new(),
            freqs: vec![
                FreqBadge {
                    dict: 1,
                    values: vec![Freq {
                        reading: String::new(),
                        value: 40000,
                        display: "40000".into(),
                    }],
                    folded: false,
                },
                FreqBadge {
                    dict: 2,
                    values: vec![Freq {
                        reading: String::new(),
                        value: 20000,
                        display: "20000".into(),
                    }],
                    folded: false,
                },
            ],
            parts: vec![Part {
                dict: 0,
                glossaries: vec![Gloss {
                    json: Ok(r#"["to conserve energy", {"type":"structured-content","content":{"tag":"a","href":"?query=x","content":"x"}}]"#.into()),
                    def_tags: String::new(),
                    term_tags: String::new(),
                    forms: Vec::new(),
                    scripts: Default::default(),
                }],
            }],
            forms: Vec::new(),
        }
    }

    /// Simplified / Traditional: the forms a dictionary names win over
    /// OpenCC (乾 qián stays 乾, where OpenCC's first choice is 干), the
    /// first dictionary naming one counts, and a Korean word is itself.
    #[test]
    fn expression_scripts() {
        let mut g = group();
        g.headword = "乾".into();
        let named = |simplified: Option<&str>, traditional: Option<&str>| Gloss {
            json: Ok(r#"["x"]"#.into()),
            def_tags: String::new(),
            term_tags: String::new(),
            forms: Vec::new(),
            scripts: hanstat::dict::forms::Scripts {
                simplified: simplified.map(str::to_owned),
                traditional: traditional.map(str::to_owned),
            },
        };
        let both = "{expression-simplified}|{expression-traditional}";
        let fill = |g: &Group| {
            let f = Fill {
                g,
                typed: None,
                sentence: None,
                titles: &[],
                book: "",
                audio: &Audio::default(),
            };
            f.apply(both)
        };
        g.parts[0].glossaries = vec![named(None, None)];
        assert_eq!(fill(&g), "干|乾");
        g.parts[0].glossaries = vec![named(None, Some("乾")), named(Some("乾"), Some("x"))];
        assert_eq!(fill(&g), "乾|乾");
        g.headword = "后".into();
        g.parts[0].glossaries = vec![named(None, None)];
        assert_eq!(fill(&g), "后|後");
        let mut k = Group::unlisted("먹다");
        k.parts = g.parts.clone();
        assert_eq!(fill(&k), "먹다|먹다");
    }

    /// A word no dictionary has: what the user typed fills the reading and
    /// definitions, escaped and with its lines; nothing typed, empty.
    #[test]
    fn typed_word_templates() {
        let g = Group::unlisted("林黛玉");
        let sentence = Sentence {
            text: "林黛玉笑了。".chars().collect(),
            at: 0,
        };
        let typed = Typed {
            reading: " Lín Dàiyù ".into(),
            definition: "Lin Daiyu <heroine>\r\nof Dream".into(),
        };
        let f = Fill {
            g: &g,
            typed: Some(&typed),
            sentence: Some(&sentence),
            titles: &[],
            book: "红楼梦",
            audio: &Audio::default(),
        };
        assert_eq!(f.apply("{expression}|{reading}"), "林黛玉|Lín Dàiyù");
        let def = "Lin Daiyu &lt;heroine&gt;<br>of Dream";
        for m in ["{main-definition}", "{glossary}", "{glossary-first}"] {
            assert_eq!(f.apply(m), def, "{m}");
        }
        assert_eq!(f.apply("{sentence}"), "<b>林黛玉</b>笑了。");
        assert_eq!(f.apply("[{frequencies}]"), "[]");
        let f = Fill { typed: None, ..f };
        assert_eq!(f.apply("[{reading}|{main-definition}|{glossary}]"), "[||]");
    }

    #[test]
    fn templates() {
        let g = group();
        let sentence = Sentence {
            text: "为了明天而养精蓄锐。".chars().collect(),
            at: 5,
        };
        let titles = vec![
            "CC-CEDICT".to_owned(),
            "BLCU".to_owned(),
            "SUBTLEX<".to_owned(),
        ];
        let f = Fill {
            g: &g,
            typed: None,
            sentence: Some(&sentence),
            titles: &titles,
            book: "通往夏天的隧道",
            audio: &Audio::default(),
        };
        assert_eq!(f.apply("{expression}"), "养精蓄锐");
        assert_eq!(f.apply("{sentence}"), "为了明天而<b>养精蓄锐</b>。");
        assert_eq!(
            f.apply("{cloze-prefix}|{cloze-body}|{cloze-suffix}"),
            "为了明天而|养精蓄锐|。"
        );
        assert_eq!(
            f.apply("{document-title} | hanstat"),
            "通往夏天的隧道 | hanstat"
        );
        assert_eq!(
            f.apply("{cloze-prefix}<b>{cloze-body}</b>{cloze-suffix}"),
            f.apply("{sentence}")
        );
        assert_eq!(f.apply("[{audio}{screenshot}{popup-selection-text}]"), "[]");
        assert_eq!(f.apply("{main-definition}"), f.apply("{glossary-first}"));
        // 2 / (1/40000 + 1/20000)
        assert_eq!(f.apply("{frequency-harmonic-rank}"), "26666");
        assert!(
            f.apply("{frequencies}")
                .contains("<li>SUBTLEX&lt;: 20000</li>")
        );
        let gl = f.apply("{glossary}");
        assert!(gl.starts_with(r#"<div style="text-align: left;" class="yomitan-glossary"><div data-dictionary="CC-CEDICT"><i>(CC-CEDICT)</i>"#), "{gl}");
        assert!(
            gl.contains("to conserve energy") && !gl.contains("<a "),
            "links become text: {gl}"
        );
        // One list's rank, by its title as a marker name; a list without
        // the word gives nothing, an unknown one stays.
        assert_eq!(freq_marker_name("SUBTLEX<"), "subtlex");
        assert_eq!(freq_marker_name("Danmei"), "danmei");
        assert_eq!(
            freq_marker_name("中文地名 · Chinese Place Names"),
            "中文地名-chinese-place-names"
        );
        assert_eq!(
            f.apply("{single-frequency-blcu}|{single-frequency-subtlex}"),
            "40000|20000"
        );
        assert_eq!(f.apply("[{single-frequency-cc-cedict}]"), "[]");
        assert_eq!(
            f.apply("{single-frequency-danmei}"),
            "{single-frequency-danmei}"
        );
        // No dictionary names its forms: OpenCC's tables.
        assert_eq!(
            f.apply("{expression-simplified}|{expression-traditional}"),
            "养精蓄锐|養精蓄銳"
        );
        // Unknown markers and stray braces stay as written.
        assert_eq!(f.apply("{nope} {x {expression}}"), "{nope} {x 养精蓄锐}");
        // In a popup, no sentence: empty.
        let f = Fill {
            sentence: None,
            ..f
        };
        assert_eq!(f.apply("[{sentence}]"), "[]");
        let audio = Audio {
            word: "[sound:hanstat_1.mp3]".into(),
            sentence: "[sound:hanstat_2.mp3]".into(),
        };
        let f = Fill { audio: &audio, ..f };
        assert_eq!(
            f.apply("{audio}|{sentence-audio}"),
            "[sound:hanstat_1.mp3]|[sound:hanstat_2.mp3]"
        );
    }

    #[test]
    fn field_guesses() {
        let lapis = [
            "Expression",
            "ExpressionReading",
            "ExpressionAudio",
            "SelectionText",
            "MainDefinition",
            "DefinitionPicture",
            "Sentence",
            "SentenceAudio",
            "Picture",
            "Glossary",
            "Hint",
            "IsWordAndSentenceCard",
            "IsClickCard",
            "IsSentenceCard",
            "IsAudioCard",
            "Frequency",
            "FreqSort",
            "MiscInfo",
        ];
        let got: Vec<(String, String)> = lapis
            .iter()
            .enumerate()
            .map(|(i, f)| (f.to_string(), default_template(f, i == 0)))
            .filter(|(_, t)| !t.is_empty())
            .collect();
        // As the user's Yomitan has them for Lapis.
        let want = [
            ("Expression", "{expression}"),
            ("ExpressionReading", "{reading}"),
            ("ExpressionAudio", "{audio}"),
            ("SelectionText", "{popup-selection-text}"),
            ("MainDefinition", "{main-definition}"),
            (
                "Sentence",
                "{cloze-prefix}<b>{cloze-body}</b>{cloze-suffix}",
            ),
            ("SentenceAudio", "{sentence-audio}"),
            ("Picture", "{screenshot}"),
            ("Glossary", "{glossary}"),
            ("Frequency", "{frequencies}"),
            ("FreqSort", "{frequency-harmonic-rank}"),
            ("MiscInfo", "{document-title}"),
        ];
        assert_eq!(
            got,
            want.iter()
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .collect::<Vec<_>>()
        );
        assert_eq!(default_template("Front", true), "{expression}");
        assert_eq!(default_template("Notes", true), "{expression}");
        assert_eq!(default_template("Notes", false), "");
    }

    type RecordedReq = (serde_json::Value, Option<Vec<u8>>);

    /// Minimal AnkiConnect stand-in on a local port recording `storeMediaFile`
    /// and `addNote` requests.
    fn mock_anki_server(
        expected_reqs: usize,
    ) -> (String, std::thread::JoinHandle<Vec<RecordedReq>>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = std::thread::spawn(move || {
            let mut seen = Vec::new();
            for _ in 0..expected_reqs {
                let (mut sock, _) = listener.accept().unwrap();
                let mut req = Vec::new();
                let mut buf = [0u8; 4096];
                loop {
                    let n = sock.read(&mut buf).unwrap();
                    if n == 0 {
                        break;
                    }
                    req.extend_from_slice(&buf[..n]);
                    let text = String::from_utf8_lossy(&req);
                    if let Some(h) = text.find("\r\n\r\n") {
                        let len: usize = text
                            .lines()
                            .find_map(|l| {
                                l.to_ascii_lowercase()
                                    .strip_prefix("content-length:")
                                    .map(|v| v.trim().parse().unwrap())
                            })
                            .unwrap_or(0);
                        if req.len() >= h + 4 + len {
                            break;
                        }
                    }
                }
                let text = String::from_utf8(req).unwrap();
                let body: serde_json::Value =
                    serde_json::from_str(&text[text.find("\r\n\r\n").unwrap() + 4..]).unwrap();
                let action = body["action"].as_str().unwrap_or("");
                let (resp_body, file_bytes) = if action == "storeMediaFile" {
                    let filename = body["params"]["filename"].as_str().unwrap();
                    let path = body["params"]["path"].as_str().unwrap();
                    let bytes = std::fs::read(path).unwrap();
                    (
                        serde_json::json!({"result": filename, "error": null}).to_string(),
                        Some(bytes),
                    )
                } else {
                    (r#"{"result": 42, "error": null}"#.to_owned(), None)
                };
                write!(
                    sock,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                    resp_body.len()
                )
                .unwrap();
                seen.push((body, file_bytes));
            }
            seen
        });
        (format!("http://127.0.0.1:{port}"), handle)
    }

    fn test_du_audio(dir: &std::path::Path) -> DuCardAudio {
        use super::super::tts::duchinese::{DecodedChapter, TimedSentence};
        let rate = 24_000u32;
        let pcm: Vec<f32> = (0..rate as usize)
            .map(|i| (i as f32 / rate as f32 * 440.0 * std::f32::consts::TAU).sin() * 0.3)
            .collect();
        let sents = vec![TimedSentence {
            range: 0..10,
            start_secs: 0.1,
        }];
        let dec = DecodedChapter::from_pcm(pcm, rate, &sents);
        DuCardAudio::for_test_decoded(dir.to_path_buf(), 0, sents, dec)
    }

    fn test_source(spine: usize, src_idx: u32) -> Source {
        Source {
            lookup: Arc::new(Lookup {
                text: "养精蓄锐".into(),
                groups: vec![group()],
            }),
            group: 0,
            sentence: Some(Arc::new(Sentence {
                text: "为了明天而养精蓄锐。".chars().collect(),
                at: 5,
            })),
            spot: Some(Spot {
                spine,
                src: src_idx,
            }),
            typed: None,
        }
    }

    #[test]
    fn korean_card_uses_its_own_deck_note_type_and_fields() {
        let (url, server) = mock_anki_server(1);
        let mut cfg = CardSettings {
            url,
            chinese: CardProfile {
                deck: "Chinese".into(),
                model: "Lapis Chinese".into(),
                fields: vec![("Expression".into(), "{expression}".into())],
                ..CardProfile::default()
            },
            ..Default::default()
        };
        assert!(cfg.ready(false));
        assert!(!cfg.ready(true));
        cfg.korean = CardProfile {
            deck: "Korean".into(),
            model: "Korean Vocab".into(),
            fields: vec![
                ("Word".into(), "{expression}".into()),
                ("IPA".into(), "{reading}".into()),
                ("Sentence".into(), "{sentence}".into()),
                ("Source".into(), "{document-title}".into()),
            ],
            tags: "korean".into(),
            check_all_models: true,
        };
        assert!(cfg.ready(true));
        let mut g = group();
        g.headword = "국물".into();
        g.reading = "국물".into();
        g.pron = vec!["[궁물]".into()];
        g.matched = 2;
        let chars: Vec<_> = "“들어와!” 국물부터 마셔. 아직 따뜻해.".chars().collect();
        let at = chars.iter().position(|&c| c == '국').unwrap();
        let src = Source {
            lookup: Arc::new(Lookup {
                text: "국물부터".into(),
                groups: vec![g],
            }),
            group: 0,
            sentence: sentence_around(&chars, at, true).map(Arc::new),
            spot: None,
            typed: None,
        };
        let client = Client::new(&cfg.url, None);
        let (_, status) = add_note(&client, &cfg, &src, &[], "소설", None, None).unwrap();
        assert!(matches!(status, Status::Added(42)));
        let requests = server.join().unwrap();
        let note = &requests[0].0["params"]["note"];
        assert_eq!(note["deckName"], "Korean");
        assert_eq!(note["modelName"], "Korean Vocab");
        assert_eq!(note["fields"]["Word"], "국물");
        assert_eq!(note["fields"]["IPA"], "[궁물]");
        assert_eq!(note["fields"]["Sentence"], "<b>국물</b>부터 마셔.");
        assert_eq!(note["fields"]["Source"], "소설");
        assert_eq!(note["fields"].as_object().unwrap().len(), 4);
        assert_eq!(note["tags"], serde_json::json!(["korean"]));
        assert_eq!(
            requests[0].0["params"]["note"]["options"]["duplicateScopeOptions"]["checkAllModels"],
            true
        );
    }

    /// Settings saved when Korean shared Chinese's note type: Korean gets a
    /// copy of it with its own deck, and Chinese's keys stay where they were.
    #[test]
    fn old_settings_split_into_profiles() {
        let old = r#"{"enabled":true,"url":"http://127.0.0.1:8765","key":"","deck":"中文",
            "korean_deck":"한국어","model":"Lapis Chinese",
            "fields":[["Expression","{expression}"],["SentenceAudio",""]],
            "tags":"mined","check_all_models":true,"sentence_audio_set":false}"#;
        let mut s: CardSettings = serde_json::from_str(old).unwrap();
        assert_eq!(s.chinese.deck, "中文");
        assert_eq!(s.chinese.tags, "mined");
        assert!(!s.ready(true));
        assert!(s.split_korean() | s.add_sentence_audio());
        assert!(!s.split_korean());
        assert_eq!(s.korean.deck, "한국어");
        assert_eq!(s.korean.model, "Lapis Chinese");
        assert_eq!(s.korean.fields, s.chinese.fields);
        assert_eq!(s.korean.fields[1].1, "{sentence-audio}");
        assert!(s.korean.check_all_models);
        assert!(s.ready(true));

        let json = serde_json::to_value(&s).unwrap();
        assert_eq!(json["deck"], "中文");
        assert_eq!(json["model"], "Lapis Chinese");
        assert_eq!(json["korean"]["deck"], "한국어");
        assert!(json.get("korean_deck").is_none());
        assert_eq!(serde_json::from_value::<CardSettings>(json).unwrap(), s);

        // Korean on Chinese's deck wasn't allowed: it stays to be chosen.
        let mut s: CardSettings = serde_json::from_str(&old.replace("한국어", "中文")).unwrap();
        assert!(s.split_korean());
        assert_eq!(s.korean.deck, "");
        assert_eq!(s.korean.model, "Lapis Chinese");
        assert!(!s.ready(true));

        // Never set up for Korean: nothing to move.
        let mut s: CardSettings =
            serde_json::from_str(&old.replace(r#""korean_deck":"한국어","#, "")).unwrap();
        assert!(!s.split_korean());
        assert_eq!(s.korean, CardProfile::default());
    }

    #[test]
    fn add_note_uses_duchinese_sentence_audio_without_tts_voice() {
        let dir = tempfile::tempdir().unwrap();
        let du = test_du_audio(dir.path());
        let (url, server) = mock_anki_server(2);
        let client = Client::new(&url, None);
        let cfg = CardSettings {
            url,
            chinese: CardProfile {
                deck: "中文".into(),
                model: "Lapis Chinese".into(),
                fields: vec![
                    ("Expression".into(), "{expression}".into()),
                    ("SentenceAudio".into(), "{sentence-audio}".into()),
                ],
                ..CardProfile::default()
            },
            ..CardSettings::default()
        };
        let src = test_source(0, 5);
        let (_, st) =
            add_note(&client, &cfg, &src, &[], "DuChinese Story", None, Some(&du)).unwrap();
        assert_eq!(st, Status::Added(42));
        let reqs = server.join().unwrap();
        assert_eq!(reqs.len(), 2);
        assert_eq!(reqs[0].0["action"], "storeMediaFile");
        let stored_name = reqs[0].0["params"]["filename"].as_str().unwrap();
        assert!(stored_name.starts_with("hanstat_du_"));
        assert!(stored_name.ends_with(".opus"));
        assert_eq!(&reqs[0].1.as_ref().unwrap()[..4], b"OggS");
        assert_eq!(reqs[1].0["action"], "addNote");
        assert_eq!(
            reqs[1].0["params"]["note"]["fields"]["SentenceAudio"],
            format!("[sound:{stored_name}]")
        );
    }

    #[test]
    fn add_note_uses_duchinese_sentence_audio_and_reports_only_missing_word_audio() {
        let dir = tempfile::tempdir().unwrap();
        let du = test_du_audio(dir.path());
        let (url, server) = mock_anki_server(2);
        let client = Client::new(&url, None);
        let cfg = CardSettings {
            url,
            chinese: CardProfile {
                deck: "中文".into(),
                model: "Lapis Chinese".into(),
                fields: vec![
                    ("Expression".into(), "{expression}".into()),
                    ("ExpressionAudio".into(), "{audio}".into()),
                    ("SentenceAudio".into(), "{sentence-audio}".into()),
                ],
                ..CardProfile::default()
            },
            ..CardSettings::default()
        };
        let src = test_source(0, 5);
        let (_, st) =
            add_note(&client, &cfg, &src, &[], "DuChinese Story", None, Some(&du)).unwrap();
        match st {
            Status::AddedWithout(42, msg) => {
                assert!(msg.contains("no word audio"), "unexpected msg: {msg}");
            }
            other => panic!("expected AddedWithout, got {other:?}"),
        }
        let reqs = server.join().unwrap();
        assert_eq!(reqs[0].0["action"], "storeMediaFile");
        let stored_name = reqs[0].0["params"]["filename"].as_str().unwrap();
        assert_eq!(reqs[1].0["params"]["note"]["fields"]["ExpressionAudio"], "");
        assert_eq!(
            reqs[1].0["params"]["note"]["fields"]["SentenceAudio"],
            format!("[sound:{stored_name}]")
        );
    }

    #[test]
    fn add_note_falls_back_when_duchinese_chapter_has_no_audio() {
        let dir = tempfile::tempdir().unwrap();
        let du = test_du_audio(dir.path());
        let (url, server) = mock_anki_server(1);
        let client = Client::new(&url, None);
        let cfg = CardSettings {
            url,
            chinese: CardProfile {
                deck: "中文".into(),
                model: "Lapis Chinese".into(),
                fields: vec![
                    ("Expression".into(), "{expression}".into()),
                    ("SentenceAudio".into(), "{sentence-audio}".into()),
                ],
                ..CardProfile::default()
            },
            ..CardSettings::default()
        };
        // Spine 1 has no downloaded DuChinese audio; with no TTS voice, note
        // has no sentence audio and reports missing read-aloud voice.
        let src = test_source(1, 5);
        let (_, st) =
            add_note(&client, &cfg, &src, &[], "DuChinese Story", None, Some(&du)).unwrap();
        match st {
            Status::AddedWithout(42, msg) => {
                assert!(msg.contains("no audio"), "unexpected msg: {msg}");
            }
            other => panic!("expected AddedWithout, got {other:?}"),
        }
        let reqs = server.join().unwrap();
        assert_eq!(reqs.len(), 1);
        assert_eq!(reqs[0].0["action"], "addNote");
        assert_eq!(reqs[0].0["params"]["note"]["fields"]["SentenceAudio"], "");
    }

    #[test]
    fn add_note_prefers_duchinese_over_tts_for_sentence_and_falls_back_per_chapter() {
        let dir = tempfile::tempdir().unwrap();
        let du = test_du_audio(dir.path());
        let voice = CardVoice::for_test(dir.path().join("tts-clips"));
        voice.seed_test_clip("养精蓄锐", b"word-mp3");
        voice.seed_test_clip("为了明天而养精蓄锐。", b"tts-sentence-mp3");

        // Chapter 0 has DuChinese audio: word uses TTS, sentence uses DuChinese.
        let (url, server) = mock_anki_server(3);
        let client = Client::new(&url, None);
        let cfg = CardSettings {
            url,
            chinese: CardProfile {
                deck: "中文".into(),
                model: "Lapis Chinese".into(),
                fields: vec![
                    ("Expression".into(), "{expression}".into()),
                    ("ExpressionAudio".into(), "{audio}".into()),
                    ("SentenceAudio".into(), "{sentence-audio}".into()),
                ],
                ..CardProfile::default()
            },
            ..CardSettings::default()
        };
        let src0 = test_source(0, 5);
        let (_, st0) = add_note(
            &client,
            &cfg,
            &src0,
            &[],
            "DuChinese Story",
            Some(&voice),
            Some(&du),
        )
        .unwrap();
        assert_eq!(st0, Status::Added(42));
        let reqs0 = server.join().unwrap();
        assert_eq!(reqs0.len(), 3);
        assert_eq!(reqs0[0].1.as_deref(), Some(b"word-mp3".as_slice()));
        let sent_name0 = reqs0[1].0["params"]["filename"].as_str().unwrap();
        assert!(sent_name0.starts_with("hanstat_du_"));
        assert_eq!(&reqs0[1].1.as_ref().unwrap()[..4], b"OggS");
        assert_eq!(
            reqs0[2].0["params"]["note"]["fields"]["SentenceAudio"],
            format!("[sound:{sent_name0}]")
        );

        // Chapter 1 has no DuChinese audio: both word and sentence use TTS.
        let (url, server) = mock_anki_server(3);
        let client = Client::new(&url, None);
        let cfg1 = CardSettings { url, ..cfg };
        let src1 = test_source(1, 5);
        let (_, st1) = add_note(
            &client,
            &cfg1,
            &src1,
            &[],
            "DuChinese Story",
            Some(&voice),
            Some(&du),
        )
        .unwrap();
        assert_eq!(st1, Status::Added(42));
        let reqs1 = server.join().unwrap();
        assert_eq!(reqs1.len(), 3);
        assert_eq!(reqs1[0].1.as_deref(), Some(b"word-mp3".as_slice()));
        assert_eq!(reqs1[1].1.as_deref(), Some(b"tts-sentence-mp3".as_slice()));
        let sent_name1 = reqs1[1].0["params"]["filename"].as_str().unwrap();
        assert!(sent_name1.starts_with("hanstat_"));
        assert!(!sent_name1.starts_with("hanstat_du_"));
        assert!(sent_name1.ends_with(".mp3"));
    }
}
