//! Per-device, per-part flashcard typography: fonts, weights, and sizes with
//! 2-tier scoping (per-language defaults + sparse per-deck overrides).
//!
//! Shared between Desktop (`src/desktop/views/review/`) and Android
//! (`crates/android-reader/src/review.rs` -> Kotlin `ReviewCardView.kt`).

use crate::card::{Block, Drawn, Line, Pitch, Span, Style, Toned};
use hanstat_dict::gloss::{GlossLine, GlossLineKind, GlossSpan};
use hanstat_reading_core::lang::Lang;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

pub const MIN_SCALE: f32 = 0.75;
pub const MAX_SCALE: f32 = 1.50;

/// One independently configurable part of a flashcard.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CardPart {
    Word,
    Reading,
    Meaning,
    Sentence,
    Dictionary,
    Notes,
}

impl CardPart {
    pub const ALL: [Self; 6] = [
        Self::Word,
        Self::Reading,
        Self::Meaning,
        Self::Sentence,
        Self::Dictionary,
        Self::Notes,
    ];

    pub const fn index(self) -> usize {
        match self {
            Self::Word => 0,
            Self::Reading => 1,
            Self::Meaning => 2,
            Self::Sentence => 3,
            Self::Dictionary => 4,
            Self::Notes => 5,
        }
    }

    pub const fn tag(self) -> &'static str {
        match self {
            Self::Word => "word",
            Self::Reading => "reading",
            Self::Meaning => "meaning",
            Self::Sentence => "sentence",
            Self::Dictionary => "dictionary",
            Self::Notes => "notes",
        }
    }

    pub fn from_tag(tag: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.tag() == tag)
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Word => "Word",
            Self::Reading => "Reading",
            Self::Meaning => "Meaning",
            Self::Sentence => "Sentence",
            Self::Dictionary => "Dictionary",
            Self::Notes => "Notes & translation",
        }
    }

    pub const fn short_label(self) -> &'static str {
        match self {
            Self::Word => "Word",
            Self::Reading => "Reading",
            Self::Meaning => "Meaning",
            Self::Sentence => "Sentence",
            Self::Dictionary => "Dictionary",
            Self::Notes => "Notes",
        }
    }

    pub const fn description(self) -> &'static str {
        match self {
            Self::Word => "Headword (auto-fits long words)",
            Self::Reading => "Pinyin / kana above word & ruby",
            Self::Meaning => "Main definition & plain card text",
            Self::Sentence => "Example sentence & typed answer",
            Self::Dictionary => "Structured dictionary glossaries",
            Self::Notes => "Translation, source, hints, notes",
        }
    }

    /// Default unscaled base size in px / sp (matches legacy hardcoded sizes).
    pub const fn default_size(self) -> f32 {
        match self {
            Self::Word => 62.0,
            Self::Reading => 18.0,
            Self::Meaning => 20.0,
            Self::Sentence => 20.0,
            Self::Dictionary => 14.5,
            Self::Notes => 15.0,
        }
    }

    /// `(min, max, step)` in px / sp.
    pub const fn size_bounds(self) -> (f32, f32, f32) {
        match self {
            Self::Word => (28.0, 112.0, 2.0),
            Self::Reading => (12.0, 40.0, 1.0),
            Self::Meaning => (12.0, 36.0, 1.0),
            Self::Sentence => (14.0, 44.0, 1.0),
            Self::Dictionary => (11.0, 30.0, 1.0),
            Self::Notes => (11.0, 28.0, 1.0),
        }
    }

    /// Clamp a size value to this part's legal range.
    pub fn clamp_size(self, size: f32) -> f32 {
        let (min, max, _) = self.size_bounds();
        if !size.is_finite() {
            return self.default_size();
        }
        size.clamp(min, max)
    }

    /// Whether bilingual/Latin fonts should also be listed for this part on CJK cards.
    pub const fn allows_latin_fonts(self) -> bool {
        matches!(
            self,
            Self::Reading | Self::Meaning | Self::Dictionary | Self::Notes
        )
    }

    /// Whether `Auto` defaults to the active Reader font for `script`.
    pub const fn auto_uses_reader_font(self, script: ScriptKey) -> bool {
        match self {
            Self::Word | Self::Sentence => true,
            Self::Reading => matches!(script, ScriptKey::Ja),
            Self::Meaning | Self::Dictionary | Self::Notes => false,
        }
    }
}

/// Script bucket for language-level card typography (matches Reader font slots).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScriptKey {
    ZhHans,
    ZhHant,
    Ja,
    Ko,
    Latin,
}

impl ScriptKey {
    pub const ALL: [Self; 5] = [Self::ZhHans, Self::ZhHant, Self::Ja, Self::Ko, Self::Latin];

    pub const fn of(lang: Option<Lang>, traditional: bool) -> Self {
        match lang {
            Some(Lang::Zh) if traditional => Self::ZhHant,
            Some(Lang::Zh) => Self::ZhHans,
            Some(Lang::Ja) => Self::Ja,
            Some(Lang::Ko) => Self::Ko,
            Some(Lang::En | Lang::De | Lang::Fr | Lang::Es) | None => Self::Latin,
        }
    }

    pub const fn tag(self) -> &'static str {
        match self {
            Self::ZhHans => "zh_hans",
            Self::ZhHant => "zh_hant",
            Self::Ja => "ja",
            Self::Ko => "ko",
            Self::Latin => "latin",
        }
    }

    pub fn from_tag(tag: &str) -> Option<Self> {
        match tag.trim().to_ascii_lowercase().as_str() {
            "zh_hans" | "zh-hans" | "zh" | "simplified" => Some(Self::ZhHans),
            "zh_hant" | "zh-hant" | "traditional" => Some(Self::ZhHant),
            "ja" | "japanese" => Some(Self::Ja),
            "ko" | "korean" => Some(Self::Ko),
            "latin" | "en" | "de" | "fr" | "es" => Some(Self::Latin),
            _ => None,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::ZhHans => "简体中文",
            Self::ZhHant => "繁體中文",
            Self::Ja => "日本語",
            Self::Ko => "한국어",
            Self::Latin => "Latin",
        }
    }

    pub const fn lang(self) -> Lang {
        match self {
            Self::ZhHans | Self::ZhHant => Lang::Zh,
            Self::Ja => Lang::Ja,
            Self::Ko => Lang::Ko,
            Self::Latin => Lang::En,
        }
    }

    pub const fn is_traditional(self) -> bool {
        matches!(self, Self::ZhHant)
    }
}

/// Which font family a card part uses.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", content = "family", rename_all = "snake_case")]
pub enum CardFontChoice {
    /// Default for this part (Reader for Word/Sentence/JA Reading, Dictionary font for Dictionary, App UI for others).
    #[default]
    Auto,
    /// Always follow the active Reader font for the card's script.
    Reader,
    /// Always follow the app UI font.
    Ui,
    /// A specific installed/downloaded font family name.
    Family(String),
}

impl CardFontChoice {
    pub fn custom_family(&self) -> Option<&str> {
        match self {
            Self::Family(name) if !name.trim().is_empty() => Some(name.as_str()),
            _ => None,
        }
    }
}

/// Sparse per-part typography settings (used at both language and deck-override levels).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PartOverride {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font: Option<CardFontChoice>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weight: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<f32>,
}

impl PartOverride {
    pub fn is_empty(&self) -> bool {
        self.font.is_none() && self.weight.is_none() && self.size.is_none()
    }
}

/// Sparse typography settings for one scope (either a language/script or a specific deck).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScopeTypography {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scale: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub larger_question: Option<bool>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub parts: BTreeMap<CardPart, PartOverride>,
}

impl ScopeTypography {
    pub fn is_empty(&self) -> bool {
        self.scale.is_none()
            && self.larger_question.is_none()
            && self.parts.values().all(PartOverride::is_empty)
    }

    pub fn override_count(&self) -> usize {
        let mut n = usize::from(self.scale.is_some()) + usize::from(self.larger_question.is_some());
        n += self.parts.values().filter(|p| !p.is_empty()).count();
        n
    }

    pub fn prune_empty(&mut self) {
        self.parts.retain(|_, p| !p.is_empty());
    }

    pub fn part(&self, part: CardPart) -> Option<&PartOverride> {
        self.parts.get(&part).filter(|p| !p.is_empty())
    }

    pub fn part_mut(&mut self, part: CardPart) -> &mut PartOverride {
        self.parts.entry(part).or_default()
    }
}

/// Per-device persisted flashcard typography preferences.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CardTypographyPrefs {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub by_script: BTreeMap<ScriptKey, ScopeTypography>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub by_deck: BTreeMap<i64, ScopeTypography>,
}

/// Resolved typography for a single card part.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ResolvedPart {
    pub font: CardFontChoice,
    pub weight: Option<u16>,
    /// Base unscaled size in px / sp.
    pub size: f32,
    /// True if any property of this part came from a deck override rather than the language/default.
    pub from_deck: bool,
    pub font_from_deck: bool,
    pub weight_from_deck: bool,
    pub size_from_deck: bool,
}

/// Concrete resolved typography for rendering a flashcard.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ResolvedCardTypography {
    pub script: ScriptKey,
    pub scale: f32,
    pub scale_from_deck: bool,
    pub larger_question: bool,
    pub larger_question_from_deck: bool,
    pub parts: [ResolvedPart; 6],
}

impl Default for ResolvedCardTypography {
    fn default() -> Self {
        CardTypographyPrefs::default().resolve(ScriptKey::Latin, &[])
    }
}

impl ResolvedCardTypography {
    pub fn part(&self, part: CardPart) -> &ResolvedPart {
        &self.parts[part.index()]
    }

    /// Effective size in logical px/sp (before OS/UI scale) for non-Word parts.
    pub fn effective_size(&self, part: CardPart, question: bool) -> f32 {
        let base = self.part(part).size;
        let boost = if question && self.larger_question {
            match part {
                CardPart::Sentence | CardPart::Meaning => 1.2,
                _ => 1.0,
            }
        } else {
            1.0
        };
        (base * boost * self.scale).clamp(9.0, 180.0)
    }

    /// Auto-fitted Word size matching `card::word_size` at default settings (`62.0`, `scale = 1.0`, `larger_question = true`).
    pub fn word_size(&self, ems: f32, room: f32, question: bool) -> f32 {
        word_size_for(
            ems,
            room,
            question,
            self.part(CardPart::Word).size,
            self.scale,
            self.larger_question,
        )
    }
}

/// Auto-fit headword size given widest line in ems, available room, side, target base size, scale, and question boost.
pub fn word_size_for(
    ems: f32,
    room: f32,
    question: bool,
    base_size: f32,
    scale: f32,
    larger_question: bool,
) -> f32 {
    let base = CardPart::Word.clamp_size(base_size);
    let scale = clamp_scale(scale);
    let scaled = (base * scale).clamp(22.0, 168.0);
    let (most, least) = if question && larger_question {
        let most = (scaled * (112.0 / 62.0)).clamp(22.0, 180.0);
        let least = (scaled * (56.0 / 62.0)).clamp(22.0, most);
        (most, least)
    } else {
        let most = scaled;
        let least = (scaled * (40.0 / 62.0)).clamp(22.0, most);
        (most, least)
    };
    let one = room / (ems + 0.1);
    let size = if one >= least {
        one
    } else {
        (room / (ems * 0.55 + 0.6)).min(least)
    };
    size.clamp(22.0, most)
}

pub fn clamp_scale(scale: f32) -> f32 {
    if !scale.is_finite() || scale <= 0.0 {
        return 1.0;
    }
    ((scale * 20.0).round() / 20.0).clamp(MIN_SCALE, MAX_SCALE)
}

impl CardTypographyPrefs {
    pub fn from_json(raw: &str) -> Self {
        let mut prefs: Self = serde_json::from_str(raw).unwrap_or_default();
        prefs.sanitize();
        prefs
    }

    pub fn to_json_pretty(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_else(|_| "{}".to_owned())
    }

    pub fn sanitize(&mut self) {
        let clean_scope = |s: &mut ScopeTypography| {
            if let Some(sc) = s.scale {
                s.scale = Some(clamp_scale(sc));
            }
            for (&part, po) in &mut s.parts {
                if let Some(sz) = po.size {
                    po.size = Some(part.clamp_size(sz));
                }
                if let Some(w) = po.weight {
                    po.weight = Some(w.clamp(100, 900));
                }
                if let Some(CardFontChoice::Family(ref name)) = po.font
                    && name.trim().is_empty()
                {
                    po.font = None;
                }
            }
            s.prune_empty();
        };
        for s in self.by_script.values_mut() {
            clean_scope(s);
        }
        self.by_script.retain(|_, s| !s.is_empty());
        for s in self.by_deck.values_mut() {
            clean_scope(s);
        }
        self.by_deck.retain(|_, s| !s.is_empty());
    }

    /// Resolves effective typography walking `deck_chain` (innermost deck first) -> `by_script[script]` -> defaults.
    pub fn resolve(&self, script: ScriptKey, deck_chain: &[i64]) -> ResolvedCardTypography {
        let lang_scope = self.by_script.get(&script);

        let deck_scale = deck_chain.iter().find_map(|id| self.by_deck.get(id)?.scale);
        let scale = clamp_scale(
            deck_scale
                .or_else(|| lang_scope.and_then(|s| s.scale))
                .unwrap_or(1.0),
        );

        let deck_larger = deck_chain
            .iter()
            .find_map(|id| self.by_deck.get(id)?.larger_question);
        let larger_question = deck_larger
            .or_else(|| lang_scope.and_then(|s| s.larger_question))
            .unwrap_or(true);

        let resolve_part = |part: CardPart| {
            let lang_p = lang_scope.and_then(|s| s.part(part));
            let deck_font = deck_chain
                .iter()
                .find_map(|id| self.by_deck.get(id)?.part(part)?.font.clone());
            let deck_weight = deck_chain
                .iter()
                .find_map(|id| self.by_deck.get(id)?.part(part)?.weight);
            let deck_size = deck_chain
                .iter()
                .find_map(|id| self.by_deck.get(id)?.part(part)?.size);

            let font_from_deck = deck_font.is_some();
            let weight_from_deck = deck_weight.is_some();
            let size_from_deck = deck_size.is_some();

            let font = deck_font
                .or_else(|| lang_p.and_then(|p| p.font.clone()))
                .unwrap_or(CardFontChoice::Auto);
            let weight = deck_weight.or_else(|| lang_p.and_then(|p| p.weight));
            let size = part.clamp_size(
                deck_size
                    .or_else(|| lang_p.and_then(|p| p.size))
                    .unwrap_or_else(|| part.default_size()),
            );

            ResolvedPart {
                font,
                weight,
                size,
                from_deck: font_from_deck || weight_from_deck || size_from_deck,
                font_from_deck,
                weight_from_deck,
                size_from_deck,
            }
        };

        ResolvedCardTypography {
            script,
            scale,
            scale_from_deck: deck_scale.is_some(),
            larger_question,
            larger_question_from_deck: deck_larger.is_some(),
            parts: [
                resolve_part(CardPart::Word),
                resolve_part(CardPart::Reading),
                resolve_part(CardPart::Meaning),
                resolve_part(CardPart::Sentence),
                resolve_part(CardPart::Dictionary),
                resolve_part(CardPart::Notes),
            ],
        }
    }

    pub fn script_scope(&self, script: ScriptKey) -> Option<&ScopeTypography> {
        self.by_script.get(&script)
    }

    pub fn deck_scope(&self, deck_id: i64) -> Option<&ScopeTypography> {
        self.by_deck.get(&deck_id)
    }

    pub fn script_scope_mut(&mut self, script: ScriptKey) -> &mut ScopeTypography {
        self.by_script.entry(script).or_default()
    }

    pub fn deck_scope_mut(&mut self, deck_id: i64) -> &mut ScopeTypography {
        self.by_deck.entry(deck_id).or_default()
    }

    pub fn deck_override_count(&self, deck_id: i64) -> usize {
        self.by_deck
            .get(&deck_id)
            .map_or(0, ScopeTypography::override_count)
    }

    pub fn has_deck_override(&self, deck_id: i64) -> bool {
        self.deck_override_count(deck_id) > 0
    }

    pub fn is_script_modified(&self, script: ScriptKey) -> bool {
        self.by_script.get(&script).is_some_and(|s| !s.is_empty())
    }

    pub fn clear_deck(&mut self, deck_id: i64) {
        self.by_deck.remove(&deck_id);
    }

    pub fn reset_script(&mut self, script: ScriptKey) {
        self.by_script.remove(&script);
    }

    /// Copies scale, `larger_question`, and numeric part sizes from `from` to every other language/script,
    /// preserving each language's own font families, weights, and all per-deck overrides.
    pub fn copy_sizes_to_all_languages(&mut self, from: ScriptKey) {
        let src = self.resolve(from, &[]);
        for script in ScriptKey::ALL {
            if script == from {
                continue;
            }
            let target = self.by_script.entry(script).or_default();
            target.scale = if (src.scale - 1.0).abs() < 0.001 {
                None
            } else {
                Some(src.scale)
            };
            target.larger_question = if src.larger_question {
                None
            } else {
                Some(false)
            };
            for part in CardPart::ALL {
                let sz = src.part(part).size;
                let default_sz = part.default_size();
                if (sz - default_sz).abs() < 0.05 {
                    if let Some(po) = target.parts.get_mut(&part) {
                        po.size = None;
                    }
                } else {
                    target.part_mut(part).size = Some(sz);
                }
            }
            target.prune_empty();
        }
        self.sanitize();
    }

    /// Removes overrides for decks that no longer exist on this device.
    pub fn prune_deleted_decks(&mut self, existing: &HashSet<i64>) -> bool {
        let before = self.by_deck.len();
        self.by_deck.retain(|id, _| existing.contains(id));
        self.by_deck.len() != before
    }

    /// Collects every explicitly named custom font family across all scripts and decks.
    pub fn all_custom_families(&self) -> Vec<String> {
        let mut out = Vec::new();
        for scope in self.by_script.values().chain(self.by_deck.values()) {
            for po in scope.parts.values() {
                if let Some(name) = po.font.as_ref().and_then(CardFontChoice::custom_family)
                    && !out.iter().any(|s: &String| s.eq_ignore_ascii_case(name))
                {
                    out.push(name.to_owned());
                }
            }
        }
        out
    }
}

/// Builds a rich sample [`Drawn`] card containing all 6 parts (Word, Reading, Meaning,
/// Sentence, Notes & translation, Dictionary gloss) for live previews in Settings and Deck Options.
pub fn sample_card(script: ScriptKey) -> Drawn {
    let text_span = |s: &str| Span {
        text: s.to_owned(),
        ..Span::default()
    };
    let accent_span = |s: &str| Span {
        text: s.to_owned(),
        bold: true,
        accent: true,
        ..Span::default()
    };
    let ruby_span = |base: &str, ruby: &str, accent: bool| Span {
        text: base.to_owned(),
        ruby: Some(ruby.to_owned()),
        bold: accent,
        accent,
        ..Span::default()
    };
    let gloss_plain = |marker: &str, text: &str| GlossLine {
        depth: 1,
        marker: marker.to_owned(),
        kind: GlossLineKind::Plain,
        spans: vec![GlossSpan {
            text: text.to_owned(),
            ..GlossSpan::default()
        }],
        ..GlossLine::default()
    };

    match script {
        ScriptKey::Ja => Drawn {
            lang: Some(Lang::Ja),
            traditional: false,
            question: vec![
                Block::Word {
                    lines: vec![Line {
                        spans: vec![text_span("黄昏")],
                        center: true,
                        ..Line::default()
                    }],
                    reading: vec![],
                    pitch: vec![],
                    sounds: vec![],
                },
                Block::Text {
                    style: Style::Sentence,
                    lines: vec![Line {
                        spans: vec![accent_span("黄昏"), text_span("の空が赤く染まった。")],
                        center: true,
                        ..Line::default()
                    }],
                },
            ],
            answer: vec![
                Block::Word {
                    lines: vec![Line {
                        spans: vec![text_span("黄昏")],
                        ..Line::default()
                    }],
                    reading: vec![Toned {
                        text: "たそがれ".to_owned(),
                        tone: 0,
                    }],
                    pitch: vec![Pitch {
                        high: vec![false, true, true, true],
                        after: true,
                        falls: 0,
                        name: "heiban",
                    }],
                    sounds: vec![],
                },
                Block::Rule,
                Block::Text {
                    style: Style::Lead,
                    lines: vec![Line {
                        spans: vec![text_span("twilight; dusk; evening")],
                        ..Line::default()
                    }],
                },
                Block::Text {
                    style: Style::Sentence,
                    lines: vec![Line {
                        spans: vec![
                            ruby_span("黄昏", "たそがれ", true),
                            text_span("の"),
                            ruby_span("空", "そら", false),
                            text_span("が"),
                            ruby_span("赤", "あか", false),
                            text_span("く"),
                            ruby_span("染", "そ", false),
                            text_span("まった。"),
                        ],
                        ..Line::default()
                    }],
                },
                Block::Text {
                    style: Style::Quiet,
                    lines: vec![
                        Line {
                            spans: vec![text_span("The twilight sky turned crimson.")],
                            ..Line::default()
                        },
                        Line {
                            spans: vec![text_span("ノルウェイの森 · Chapter 4")],
                            ..Line::default()
                        },
                    ],
                },
                Block::Rule,
                Block::Gloss {
                    title: "明鏡国語辞典".to_owned(),
                    at: 0,
                },
            ],
            glosses: vec![vec![
                gloss_plain("1.", "夕方、薄暗くなるころ。たそがれどき。「―の街を歩く」"),
                gloss_plain("2.", "盛りの時期を過ぎて衰えかけるころ。「人生の―」"),
            ]],
            ..Drawn::default()
        },
        ScriptKey::ZhHans => Drawn {
            lang: Some(Lang::Zh),
            traditional: false,
            question: vec![
                Block::Word {
                    lines: vec![Line {
                        spans: vec![text_span("彷徨")],
                        center: true,
                        ..Line::default()
                    }],
                    reading: vec![],
                    pitch: vec![],
                    sounds: vec![],
                },
                Block::Text {
                    style: Style::Sentence,
                    lines: vec![Line {
                        spans: vec![
                            text_span("他在十字路口"),
                            accent_span("彷徨"),
                            text_span("了许久，不知该往哪边走。"),
                        ],
                        center: true,
                        ..Line::default()
                    }],
                },
            ],
            answer: vec![
                Block::Word {
                    lines: vec![Line {
                        spans: vec![text_span("彷徨")],
                        ..Line::default()
                    }],
                    reading: vec![
                        Toned {
                            text: "páng".to_owned(),
                            tone: 2,
                        },
                        Toned {
                            text: " ".to_owned(),
                            tone: 0,
                        },
                        Toned {
                            text: "huáng".to_owned(),
                            tone: 2,
                        },
                    ],
                    pitch: vec![],
                    sounds: vec![],
                },
                Block::Rule,
                Block::Text {
                    style: Style::Lead,
                    lines: vec![Line {
                        spans: vec![text_span("to pace back and forth; to hesitate")],
                        ..Line::default()
                    }],
                },
                Block::Text {
                    style: Style::Sentence,
                    lines: vec![Line {
                        spans: vec![
                            text_span("他在十字路口"),
                            accent_span("彷徨"),
                            text_span("了许久，不知该往哪边走。"),
                        ],
                        ..Line::default()
                    }],
                },
                Block::Text {
                    style: Style::Quiet,
                    lines: vec![
                        Line {
                            spans: vec![text_span(
                                "He hesitated at the crossroads for a long time.",
                            )],
                            ..Line::default()
                        },
                        Line {
                            spans: vec![text_span("活着 · 第六章")],
                            ..Line::default()
                        },
                    ],
                },
                Block::Rule,
                Block::Gloss {
                    title: "现代汉语词典".to_owned(),
                    at: 0,
                },
            ],
            glosses: vec![vec![
                gloss_plain("1.", "走来走去，犹疑不决，不知往哪个方向去。"),
                gloss_plain("2.", "多用于书面语，亦作「旁皇」。"),
            ]],
            ..Drawn::default()
        },
        ScriptKey::ZhHant => Drawn {
            lang: Some(Lang::Zh),
            traditional: true,
            question: vec![
                Block::Word {
                    lines: vec![Line {
                        spans: vec![text_span("彷徨")],
                        center: true,
                        ..Line::default()
                    }],
                    reading: vec![],
                    pitch: vec![],
                    sounds: vec![],
                },
                Block::Text {
                    style: Style::Sentence,
                    lines: vec![Line {
                        spans: vec![
                            text_span("他在十字路口"),
                            accent_span("彷徨"),
                            text_span("了許久，不知該往哪邊走。"),
                        ],
                        center: true,
                        ..Line::default()
                    }],
                },
            ],
            answer: vec![
                Block::Word {
                    lines: vec![Line {
                        spans: vec![text_span("彷徨")],
                        ..Line::default()
                    }],
                    reading: vec![
                        Toned {
                            text: "páng".to_owned(),
                            tone: 2,
                        },
                        Toned {
                            text: " ".to_owned(),
                            tone: 0,
                        },
                        Toned {
                            text: "huáng".to_owned(),
                            tone: 2,
                        },
                    ],
                    pitch: vec![],
                    sounds: vec![],
                },
                Block::Rule,
                Block::Text {
                    style: Style::Lead,
                    lines: vec![Line {
                        spans: vec![text_span("to pace back and forth; to hesitate")],
                        ..Line::default()
                    }],
                },
                Block::Text {
                    style: Style::Sentence,
                    lines: vec![Line {
                        spans: vec![
                            text_span("他在十字路口"),
                            accent_span("彷徨"),
                            text_span("了許久，不知該往哪邊走。"),
                        ],
                        ..Line::default()
                    }],
                },
                Block::Text {
                    style: Style::Quiet,
                    lines: vec![
                        Line {
                            spans: vec![text_span(
                                "He hesitated at the crossroads for a long time.",
                            )],
                            ..Line::default()
                        },
                        Line {
                            spans: vec![text_span("臺北人 · 第四篇")],
                            ..Line::default()
                        },
                    ],
                },
                Block::Rule,
                Block::Gloss {
                    title: "國語辭典".to_owned(),
                    at: 0,
                },
            ],
            glosses: vec![vec![
                gloss_plain("1.", "走來走去，猶疑不決，不知往哪個方向去。"),
                gloss_plain("2.", "多用於書面語，亦作「旁皇」。"),
            ]],
            ..Drawn::default()
        },
        ScriptKey::Ko => Drawn {
            lang: Some(Lang::Ko),
            traditional: false,
            question: vec![
                Block::Word {
                    lines: vec![Line {
                        spans: vec![text_span("노을")],
                        center: true,
                        ..Line::default()
                    }],
                    reading: vec![],
                    pitch: vec![],
                    sounds: vec![],
                },
                Block::Text {
                    style: Style::Sentence,
                    lines: vec![Line {
                        spans: vec![
                            text_span("붉은 "),
                            accent_span("노을"),
                            text_span("이 잔잔한 바다 위로 번졌다."),
                        ],
                        center: true,
                        ..Line::default()
                    }],
                },
            ],
            answer: vec![
                Block::Word {
                    lines: vec![Line {
                        spans: vec![text_span("노을")],
                        ..Line::default()
                    }],
                    reading: vec![Toned {
                        text: "no-eul".to_owned(),
                        tone: 0,
                    }],
                    pitch: vec![],
                    sounds: vec![],
                },
                Block::Rule,
                Block::Text {
                    style: Style::Lead,
                    lines: vec![Line {
                        spans: vec![text_span("sunset glow; afterglow in the sky")],
                        ..Line::default()
                    }],
                },
                Block::Text {
                    style: Style::Sentence,
                    lines: vec![Line {
                        spans: vec![
                            text_span("붉은 "),
                            accent_span("노을"),
                            text_span("이 잔잔한 바다 위로 번졌다."),
                        ],
                        ..Line::default()
                    }],
                },
                Block::Text {
                    style: Style::Quiet,
                    lines: vec![
                        Line {
                            spans: vec![text_span(
                                "A crimson sunset glow spread across the calm sea.",
                            )],
                            ..Line::default()
                        },
                        Line {
                            spans: vec![text_span("아몬드 · 12장")],
                            ..Line::default()
                        },
                    ],
                },
                Block::Rule,
                Block::Gloss {
                    title: "표준국어대사전".to_owned(),
                    at: 0,
                },
            ],
            glosses: vec![vec![
                gloss_plain("1.", "해가 뜨거나 질 무렵에 하늘이 붉게 물드는 현상."),
                gloss_plain("2.", "예: 저녁 노을이 지다."),
            ]],
            ..Drawn::default()
        },
        ScriptKey::Latin => Drawn {
            lang: Some(Lang::En),
            traditional: false,
            question: vec![
                Block::Word {
                    lines: vec![Line {
                        spans: vec![text_span("crepuscular")],
                        center: true,
                        ..Line::default()
                    }],
                    reading: vec![],
                    pitch: vec![],
                    sounds: vec![],
                },
                Block::Text {
                    style: Style::Sentence,
                    lines: vec![Line {
                        spans: vec![
                            text_span("Soft "),
                            accent_span("crepuscular"),
                            text_span(" light filtered through the pines."),
                        ],
                        center: true,
                        ..Line::default()
                    }],
                },
            ],
            answer: vec![
                Block::Word {
                    lines: vec![Line {
                        spans: vec![text_span("crepuscular")],
                        ..Line::default()
                    }],
                    reading: vec![Toned {
                        text: "/krɪˈpʌs.kjʊ.lər/".to_owned(),
                        tone: 0,
                    }],
                    pitch: vec![],
                    sounds: vec![],
                },
                Block::Rule,
                Block::Text {
                    style: Style::Lead,
                    lines: vec![Line {
                        spans: vec![text_span("of, resembling, or relating to twilight")],
                        ..Line::default()
                    }],
                },
                Block::Text {
                    style: Style::Sentence,
                    lines: vec![Line {
                        spans: vec![
                            text_span("Soft "),
                            accent_span("crepuscular"),
                            text_span(" light filtered through the pines."),
                        ],
                        ..Line::default()
                    }],
                },
                Block::Text {
                    style: Style::Quiet,
                    lines: vec![Line {
                        spans: vec![text_span("From Latin crepusculum (“twilight”).")],
                        ..Line::default()
                    }],
                },
                Block::Rule,
                Block::Gloss {
                    title: "Wiktionary".to_owned(),
                    at: 0,
                },
            ],
            glosses: vec![vec![
                gloss_plain("1.", "Relating to twilight; dim or indistinct."),
                gloss_plain("2.", "(zoology) Active primarily during dawn and dusk."),
            ]],
            ..Drawn::default()
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::card::word_size;

    #[test]
    fn default_word_size_matches_legacy() {
        let resolved = CardTypographyPrefs::default().resolve(ScriptKey::Ja, &[]);
        for ems in [1.0, 2.0, 4.0, 8.0, 14.0] {
            for room in [300.0, 560.0, 700.0] {
                for q in [true, false] {
                    let legacy = word_size(ems, room, q);
                    let now = resolved.word_size(ems, room, q);
                    assert!(
                        (legacy - now).abs() < 0.01,
                        "ems={ems} room={room} q={q}: legacy={legacy} now={now}"
                    );
                }
            }
        }
    }

    #[test]
    fn cascade_subdeck_parent_language_default() {
        let mut prefs = CardTypographyPrefs::default();
        // Language default: Sentence = 24, Word = Noto Sans JP
        prefs
            .script_scope_mut(ScriptKey::Ja)
            .part_mut(CardPart::Sentence)
            .size = Some(24.0);
        prefs
            .script_scope_mut(ScriptKey::Ja)
            .part_mut(CardPart::Word)
            .font = Some(CardFontChoice::Family("Noto Sans JP".into()));
        // Parent deck (10): scale = 1.15, Reading size = 22
        prefs.deck_scope_mut(10).scale = Some(1.15);
        prefs.deck_scope_mut(10).part_mut(CardPart::Reading).size = Some(22.0);
        // Child deck (20): Word font = Klee One, Word size = 72
        prefs.deck_scope_mut(20).part_mut(CardPart::Word).font =
            Some(CardFontChoice::Family("Klee One".into()));
        prefs.deck_scope_mut(20).part_mut(CardPart::Word).size = Some(72.0);

        let r = prefs.resolve(ScriptKey::Ja, &[20, 10]);
        assert!((r.scale - 1.15).abs() < 0.001);
        assert!(r.scale_from_deck);
        assert_eq!(
            r.part(CardPart::Word).font,
            CardFontChoice::Family("Klee One".into())
        );
        assert_eq!(r.part(CardPart::Word).size, 72.0);
        assert!(r.part(CardPart::Word).from_deck);
        assert_eq!(r.part(CardPart::Reading).size, 22.0);
        assert!(r.part(CardPart::Reading).from_deck);
        assert_eq!(r.part(CardPart::Sentence).size, 24.0);
        assert!(!r.part(CardPart::Sentence).from_deck);
        assert_eq!(r.part(CardPart::Notes).size, CardPart::Notes.default_size());
    }

    #[test]
    fn copy_sizes_preserves_fonts_and_deck_overrides() {
        let mut prefs = CardTypographyPrefs::default();
        prefs.script_scope_mut(ScriptKey::Ja).scale = Some(1.10);
        prefs.script_scope_mut(ScriptKey::Ja).larger_question = Some(false);
        prefs
            .script_scope_mut(ScriptKey::Ja)
            .part_mut(CardPart::Sentence)
            .size = Some(26.0);
        prefs
            .script_scope_mut(ScriptKey::Ja)
            .part_mut(CardPart::Sentence)
            .font = Some(CardFontChoice::Family("Klee One".into()));

        prefs
            .script_scope_mut(ScriptKey::ZhHans)
            .part_mut(CardPart::Sentence)
            .font = Some(CardFontChoice::Family("LXGW WenKai".into()));
        prefs.deck_scope_mut(99).part_mut(CardPart::Word).size = Some(80.0);

        prefs.copy_sizes_to_all_languages(ScriptKey::Ja);

        let zh = prefs.resolve(ScriptKey::ZhHans, &[]);
        assert!((zh.scale - 1.10).abs() < 0.001);
        assert!(!zh.larger_question);
        assert_eq!(zh.part(CardPart::Sentence).size, 26.0);
        // Chinese font preserved!
        assert_eq!(
            zh.part(CardPart::Sentence).font,
            CardFontChoice::Family("LXGW WenKai".into())
        );
        // Deck override preserved!
        assert_eq!(
            prefs
                .resolve(ScriptKey::Ja, &[99])
                .part(CardPart::Word)
                .size,
            80.0
        );
    }

    #[test]
    fn json_round_trip_and_sanitization() {
        let mut prefs = CardTypographyPrefs::default();
        prefs.script_scope_mut(ScriptKey::ZhHant).scale = Some(2.5); // clamped to 1.50
        prefs
            .script_scope_mut(ScriptKey::ZhHant)
            .part_mut(CardPart::Word)
            .size = Some(999.0);
        prefs
            .script_scope_mut(ScriptKey::ZhHant)
            .part_mut(CardPart::Meaning)
            .font = Some(CardFontChoice::Reader);
        let json = prefs.to_json_pretty();
        let back = CardTypographyPrefs::from_json(&json);
        let r = back.resolve(ScriptKey::ZhHant, &[]);
        assert!((r.scale - MAX_SCALE).abs() < 0.001);
        assert_eq!(r.part(CardPart::Word).size, 112.0);
        assert_eq!(r.part(CardPart::Meaning).font, CardFontChoice::Reader);
    }

    #[test]
    fn sample_cards_have_all_parts() {
        for script in ScriptKey::ALL {
            let drawn = sample_card(script);
            assert!(!drawn.question.is_empty());
            assert!(!drawn.answer.is_empty());
            assert!(!drawn.glosses.is_empty());
            assert!(drawn.answer.iter().any(|b| matches!(b, Block::Word { .. })));
            assert!(
                drawn
                    .answer
                    .iter()
                    .any(|b| matches!(b, Block::Gloss { .. }))
            );
            assert!(drawn.answer.iter().any(|b| matches!(
                b,
                Block::Text {
                    style: Style::Lead,
                    ..
                }
            )));
            assert!(drawn.answer.iter().any(|b| matches!(
                b,
                Block::Text {
                    style: Style::Sentence,
                    ..
                }
            )));
            assert!(drawn.answer.iter().any(|b| matches!(
                b,
                Block::Text {
                    style: Style::Quiet,
                    ..
                }
            )));
        }
    }
}
