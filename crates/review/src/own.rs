//! The card types 夜读 makes itself. They have the same ids everywhere, so two
//! devices never have two of one, and Anki gives them back as what they are.
//! Their templates are only for Anki: here the fields say how a card looks.

use crate::Result;
use crate::store::{Act, Kind, Look, Role, Template, made_at};
use serde::{Deserialize, Serialize};
use serde_json::json;

/// In the order of the window "New card".
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Own {
    #[default]
    Word,
    /// Writing practice: clozed sentence, reading, meaning, and one-character-at-a-time pad.
    Write,
    /// Front and back.
    Sides,
    /// Text with gaps.
    Gaps,
    /// A picture with covered parts.
    Picture,
}

pub const ALL: [Own; 5] = [Own::Word, Own::Write, Own::Sides, Own::Gaps, Own::Picture];

/// Text-based card types supported for popup `+` creation and type conversion.
pub const TEXT_KINDS: [Own; 4] = [Own::Word, Own::Write, Own::Sides, Own::Gaps];

/// 2026-12-25, in milliseconds.
const DAY: i64 = 1_798_156_800_000;

const CSS: &str = "\
.card { font-family: system-ui, sans-serif; font-size: 20px; line-height: 1.5; text-align: center; color: #2b2a33; background: #fbfaf7; padding: 12px; }
.nightMode.card, .night_mode .card { color: #ecebf2; background: #1f2130; }
.word { font-size: 52px; line-height: 1.25; }
.reading { font-size: 20px; opacity: .8; }
.meaning { font-size: 23px; margin: 8px 0; }
.sentence { font-size: 24px; margin-top: 16px; }
.quiet, details { font-size: 16px; opacity: .75; margin-top: 10px; }
.sentence b, .cloze { font-weight: bold; color: #7350c0; }
.nightMode .sentence b, .nightMode .cloze { color: #fadc95; }
img { max-width: 100%; max-height: 60vh; border-radius: 8px; margin-top: 12px; }
hr { border: 0; border-top: 1px solid #8886; margin: 16px 0; }
input#typeans { font-size: 22px; text-align: center; }
";

const PICTURE_CSS: &str = "\
#image-occlusion-container { position: relative; display: inline-block; max-width: 100%; margin: 8px auto; }
#image-occlusion-container img { display: block; max-width: 100%; max-height: 80vh; margin: 0; border-radius: 0; }
#image-occlusion-canvas { position: absolute; left: 0; top: 0; --active-shape-color: #fadc95; --inactive-shape-color: #6d7494; --highlight-shape-color: #fadc9500; }
";

/// `{{#name}}…{{/name}}`
fn given(name: &str, inner: &str) -> String {
    format!("{{{{#{name}}}}}{inner}{{{{/{name}}}}}")
}

fn part(class: &str, field: &str) -> String {
    given(
        field,
        &format!("<div class=\"{class}\">{{{{{field}}}}}</div>\n"),
    )
}

impl Own {
    pub fn id(self) -> i64 {
        let n: i64 = match self {
            Self::Word => 1,
            Self::Sides => 2,
            Self::Gaps => 3,
            Self::Picture => 4,
            Self::Write => 5,
        };
        (DAY + n) << 20
    }

    pub fn of(kind: i64) -> Option<Self> {
        ALL.into_iter().find(|o| o.id() == kind)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Word => "Word",
            Self::Write => "Writing",
            Self::Sides => "Front and back",
            Self::Gaps => "Cloze",
            Self::Picture => "Picture",
        }
    }

    fn fields(self) -> &'static [(&'static str, Role)] {
        match self {
            Self::Word => &[
                ("Word", Role::Word),
                ("Reading", Role::Reading),
                ("Furigana", Role::Furigana),
                ("Meaning", Role::Meaning),
                ("Sentence", Role::Sentence),
                ("Translation", Role::Translation),
                ("Picture", Role::Picture),
                ("Word audio", Role::WordAudio),
                ("Sentence audio", Role::SentenceAudio),
                ("Pitch", Role::Pitch),
                ("Dictionaries", Role::Glossary),
                ("Source", Role::Notes),
                ("Reverse", Role::Mode),
                ("Type", Role::Mode),
            ],
            Self::Write => &[
                ("Word", Role::Word),
                ("Reading", Role::Reading),
                ("Furigana", Role::Furigana),
                ("Meaning", Role::Meaning),
                ("Sentence", Role::Sentence),
                ("Translation", Role::Translation),
                ("Picture", Role::Picture),
                ("Word audio", Role::WordAudio),
                ("Sentence audio", Role::SentenceAudio),
                ("Pitch", Role::Pitch),
                ("Dictionaries", Role::Glossary),
                ("Source", Role::Notes),
            ],
            Self::Sides => &[
                ("Front", Role::Word),
                ("Back", Role::Meaning),
                ("Source", Role::Notes),
                ("Reverse", Role::Mode),
                ("Type", Role::Mode),
            ],
            Self::Gaps => &[
                ("Text", Role::Sentence),
                ("Extra", Role::Notes),
                ("Source", Role::Notes),
                ("Type", Role::Mode),
            ],
            // The names Anki has for it.
            Self::Picture => &[
                ("Occlusion", Role::Hidden),
                ("Image", Role::Picture),
                ("Header", Role::Other),
                ("Back Extra", Role::Notes),
                ("Comments", Role::Hidden),
            ],
        }
    }

    /// Whether these are its fields.
    pub fn has(self, fields: &[String]) -> bool {
        let own = self.fields().iter().map(|f| f.0);
        own.eq(fields.iter().map(String::as_str))
    }

    pub fn roles(self) -> Vec<Role> {
        self.fields().iter().map(|f| f.1).collect()
    }

    /// Where a field of this name is.
    pub fn at(self, name: &str) -> Option<usize> {
        self.fields().iter().position(|f| f.0 == name)
    }

    fn templates(self) -> Vec<Template> {
        let card = |name: &str, question: String, answer: String| Template {
            name: name.into(),
            question,
            answer,
        };
        match self {
            Self::Word => {
                let typed = given(
                    "Type",
                    &(given("Reading", "{{type:nc:Reading}}")
                        + "{{^Reading}}{{type:Meaning}}{{/Reading}}"),
                );
                let typed_word = given("Type", "{{type:Word}}");
                let word = "<div class=\"word\">{{Word}}</div>\n";
                let rest = [
                    "<hr id=answer>\n".to_owned(),
                    part("meaning", "Meaning"),
                    part("sentence", "Sentence"),
                    "{{Sentence audio}}\n".to_owned(),
                    part("quiet", "Translation"),
                    "{{Picture}}\n".to_owned(),
                    given(
                        "Dictionaries",
                        "<details><summary>Dictionaries</summary>{{Dictionaries}}</details>\n",
                    ),
                    part("quiet", "Source"),
                ]
                .concat();
                let head = format!(
                    "{}{word}{{{{Word audio}}}}\n",
                    given(
                        "Reading",
                        "<div class=\"reading\">{{Reading}} {{Pitch}}</div>\n"
                    )
                );
                let back = "<div class=\"meaning\">{{Meaning}}</div>\n{{Picture}}\n".to_owned();
                vec![
                    card(
                        "Word",
                        format!("{word}{typed}"),
                        format!("{head}{typed}\n{rest}"),
                    ),
                    card(
                        "Other way round",
                        given("Reverse", &given("Meaning", &(back + &typed_word))),
                        format!("{head}{typed_word}\n{rest}"),
                    ),
                ]
            }
            Self::Write => {
                let word = "<div class=\"word\">{{Word}}</div>\n";
                let head = format!(
                    "{}{word}{{{{Word audio}}}}\n",
                    given(
                        "Reading",
                        "<div class=\"reading\">{{Reading}} {{Pitch}}</div>\n"
                    )
                );
                let rest = [
                    "<hr id=answer>\n".to_owned(),
                    part("meaning", "Meaning"),
                    part("sentence", "Sentence"),
                    "{{Sentence audio}}\n".to_owned(),
                    part("quiet", "Translation"),
                    "{{Picture}}\n".to_owned(),
                    given(
                        "Dictionaries",
                        "<details><summary>Dictionaries</summary>{{Dictionaries}}</details>\n",
                    ),
                    part("quiet", "Source"),
                ]
                .concat();
                // Static front for Anki export (never spoils the word); 夜读 renders the interactive writing pad.
                let prompt = given(
                    "Word",
                    &format!(
                        "<div class=\"quiet\">Write the word</div>\n{}{}{{{{Word audio}}}}\n",
                        part("reading", "Reading"),
                        part("meaning", "Meaning"),
                    ),
                );
                vec![card("Writing", prompt, format!("{head}{rest}"))]
            }
            Self::Sides => {
                let side = |a: &str, b: &str| {
                    let typed = given("Type", &format!("{{{{type:{b}}}}}"));
                    (
                        format!("<div class=\"meaning\">{{{{{a}}}}}</div>\n{typed}"),
                        format!(
                            "<div class=\"meaning\">{{{{{a}}}}}</div>\n<hr id=answer>\n{typed}\n<div class=\"meaning\">{{{{{b}}}}}</div>\n{}",
                            part("quiet", "Source")
                        ),
                    )
                };
                let (there, back) = (side("Front", "Back"), side("Back", "Front"));
                vec![
                    card("Front and back", there.0, there.1),
                    card("Other way round", given("Reverse", &back.0), back.1),
                ]
            }
            Self::Gaps => {
                let typed = given("Type", "{{type:cloze:Text}}");
                let text = "<div class=\"meaning\">{{cloze:Text}}</div>\n";
                vec![card(
                    "Cloze",
                    format!("{text}{typed}"),
                    format!(
                        "{text}{typed}\n{}{}",
                        part("quiet", "Extra"),
                        part("quiet", "Source")
                    ),
                )]
            }
            Self::Picture => {
                // What Anki's own script for these cards looks for.
                let picture = "<div style=\"display: none\">{{cloze:Occlusion}}</div>\n\
                    <div id=\"image-occlusion-container\">{{Image}}<canvas id=\"image-occlusion-canvas\"></canvas></div>\n\
                    <script>anki.imageOcclusion.setup();</script>\n";
                let head = part("meaning", "Header");
                vec![card(
                    "Picture",
                    format!("{head}{picture}"),
                    format!("{head}{picture}{}", part("quiet", "Back Extra")),
                )]
            }
        }
    }

    pub fn kind(self) -> Kind {
        let id = self.id();
        let (fields, roles) = self
            .fields()
            .iter()
            .map(|(name, role)| ((*name).to_owned(), *role))
            .unzip();
        Kind {
            id,
            name: match self {
                Self::Word => "夜读 Word",
                Self::Write => "夜读 Writing",
                Self::Sides => "夜读 Front and back",
                Self::Gaps => "夜读 Cloze",
                Self::Picture => "夜读 Picture",
            }
            .into(),
            cloze: matches!(self, Self::Gaps | Self::Picture),
            fields,
            roles,
            templates: self.templates(),
            css: if self == Self::Picture {
                format!("{CSS}{PICTURE_CSS}")
            } else {
                CSS.into()
            },
            look: Look::Auto,
            original: match self {
                // So that Anki opens its editor for pictures.
                Self::Picture => json!({ "originalStockKind": 6 }),
                _ => serde_json::Value::Null,
            },
            changed: made_at(id),
        }
    }

    /// The card type in the collection, made when it is needed first.
    pub fn ready(self, act: &Act) -> Result<Kind> {
        if let Some(kind) = Kind::read(act, self.id())? {
            return Ok(kind);
        }
        let kind = self.kind();
        act.put_kind(&kind)?;
        Ok(kind)
    }
}
