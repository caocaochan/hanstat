use hanstat_reading_core::anki_template;
use hanstat_reading_core::knowledge;
use hanstat_reading_core::lang::Lang;
use hanstat_reading_core::script;

/// Clean HTML tags, `[reading]` brackets, `{{c1::...}}` cloze, `[sound:...]`,
/// and HTML entities from an Anki field, returning the first trimmed line.
#[uniffi::export]
pub fn anki_clean_field(raw: String) -> String {
    let mut norm = hanstat_reading_core::chars::NormStats::default();
    knowledge::clean_field(&raw, &mut norm)
        .lines()
        .next()
        .map(str::trim)
        .unwrap_or("")
        .to_owned()
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct AnkiScriptForms {
    pub simplified: String,
    pub traditional: String,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct AnkiMarkerEntry {
    pub marker: String,
    pub description: String,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct AnkiUtf16Range {
    pub start: u32,
    pub end: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct AnkiClozeSplit {
    pub prefix: String,
    pub body: String,
    pub suffix: String,
    pub multi_span_html: String,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct AnkiFreqValueInput {
    pub display: String,
    pub value: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct AnkiFreqDictInput {
    pub dict_title: String,
    pub values: Vec<AnkiFreqValueInput>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct AnkiGlossInput {
    pub dict_title: String,
    pub html_glossaries: Vec<String>,
    pub gloss_tags: Vec<String>,
    pub plain_lines: Vec<String>,
    pub plain_brief: String,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct AnkiTemplateInput {
    pub headword: String,
    pub book_word: String,
    pub reading: String,
    pub pron: Vec<String>,
    pub pitch: Vec<u8>,
    /// Optional grammatical gender code (`"m"`, `"f"`, `"n"`, `"mf"`, or `""`).
    pub gender: String,
    /// Optional comma-separated deinflection trace (e.g. `"past, enclitic"`).
    pub inflection_trace: String,
    pub unlisted: bool,
    pub lang_code: String,
    pub forms: Vec<String>,
    pub typed_reading: String,
    pub typed_definition: String,
    pub glossaries: Vec<AnkiGlossInput>,
    pub freqs: Vec<AnkiFreqDictInput>,
    pub cloze_prefix: String,
    pub cloze_body: String,
    pub cloze_suffix: String,
    pub multi_span_html: String,
    pub scripts_simp: String,
    pub scripts_trad: String,
    pub book_title: String,
    pub word_audio_tag: String,
    pub sentence_audio_tag: String,
    pub picture_tag: String,
}

#[uniffi::export]
pub fn anki_standard_markers() -> Vec<AnkiMarkerEntry> {
    anki_template::ANKI_MARKERS
        .iter()
        .map(|&(m, d)| AnkiMarkerEntry {
            marker: m.to_owned(),
            description: d.to_owned(),
        })
        .collect()
}

#[uniffi::export]
pub fn fold_chinese_s2t(text: String) -> String {
    script::fold_s2t(text.trim())
}

#[uniffi::export]
pub fn anki_default_field_template(field: String, first: bool) -> String {
    anki_template::default_field_template(&field, first).to_owned()
}

#[uniffi::export]
pub fn anki_freq_marker_name(title: String) -> String {
    anki_template::freq_marker_name(&title)
}

#[uniffi::export]
pub fn anki_resolve_scripts(word: String, forms: Vec<String>, lang: String) -> AnkiScriptForms {
    let l = Lang::from_code(&lang).unwrap_or(Lang::Zh);
    let (simplified, traditional) = anki_template::resolve_scripts(&word, &forms, l);
    AnkiScriptForms {
        simplified,
        traditional,
    }
}

#[uniffi::export]
pub fn anki_extract_sentence_cloze_utf16(
    text: String,
    utf16_offset: u32,
    match_chars: u32,
    fallback_word: String,
    lang: String,
) -> AnkiClozeSplit {
    let l = Lang::from_code(&lang).unwrap_or(Lang::Zh);
    let c = anki_template::extract_surrounding_cloze_utf16_for_lang(
        &text,
        utf16_offset as usize,
        match_chars as usize,
        &fallback_word,
        l,
    );
    AnkiClozeSplit {
        prefix: c.prefix,
        body: c.body,
        suffix: c.suffix,
        multi_span_html: c.multi_span_html.unwrap_or_default(),
    }
}

/// UTF-16 multi-span cloze extraction (used for German separable verbs and
/// English phrasal verbs so every matched span is bolded in `{sentence}`).
#[uniffi::export]
pub fn anki_extract_multi_span_cloze_utf16(
    text: String,
    utf16_offset: u32,
    match_chars: u32,
    fallback_word: String,
    lang: String,
    extra_utf16_ranges: Vec<AnkiUtf16Range>,
) -> AnkiClozeSplit {
    let l = Lang::from_code(&lang).unwrap_or(Lang::Zh);
    let _ = match_chars;
    let u16_to_byte = |u: u32| -> usize {
        let mut seen = 0u32;
        for (b, ch) in text.char_indices() {
            if seen >= u {
                return b;
            }
            seen += ch.len_utf16() as u32;
        }
        text.len()
    };
    let byte_off = u16_to_byte(utf16_offset);
    let byte_spans: Vec<std::ops::Range<usize>> = extra_utf16_ranges
        .into_iter()
        .filter_map(|r| {
            let s = u16_to_byte(r.start);
            let e = u16_to_byte(r.end);
            (s < e).then_some(s..e)
        })
        .collect();
    let c = anki_template::extract_surrounding_cloze_for_lang(
        &text,
        Some(byte_off),
        &fallback_word,
        l,
        &byte_spans,
    );
    AnkiClozeSplit {
        prefix: c.prefix,
        body: c.body,
        suffix: c.suffix,
        multi_span_html: c.multi_span_html.unwrap_or_default(),
    }
}

/// What a field gets for a picture in Anki's media folder.
#[uniffi::export]
pub fn anki_picture_tag(file: String) -> String {
    anki_template::picture_tag(&file)
}

#[uniffi::export]
pub fn anki_harmonic_rank(grouped_ranks: Vec<Vec<i64>>) -> Option<i64> {
    anki_template::harmonic_rank(
        grouped_ranks
            .into_iter()
            .filter_map(|ranks| ranks.into_iter().find(|&v| v > 0)),
    )
}

/// Without the tags of its files.
pub(crate) fn card_data(input: AnkiTemplateInput) -> anki_template::AnkiCardData {
    let lang = Lang::from_code(&input.lang_code).unwrap_or(Lang::Zh);
    let headword = if !input.headword.is_empty() {
        input.headword.as_str()
    } else {
        input.book_word.as_str()
    };
    let furigana_plain = (!input.reading.is_empty() && input.reading != headword)
        .then(|| hanstat_analysis::japanese::format_anki_furigana(headword, &input.reading));
    let parsed_gender = match input.gender.trim() {
        "m" => Some(hanstat_dict::lookup::GrammaticalGender::Masculine),
        "f" => Some(hanstat_dict::lookup::GrammaticalGender::Feminine),
        "n" => Some(hanstat_dict::lookup::GrammaticalGender::Neuter),
        "mf" => Some(hanstat_dict::lookup::GrammaticalGender::MasculineFeminine),
        _ => None,
    };
    let gender = parsed_gender
        .map(|gd| gd.short_label().to_owned())
        .unwrap_or_default();
    let article = parsed_gender
        .and_then(|gd| gd.article(lang))
        .unwrap_or("")
        .to_owned();
    anki_template::AnkiCardData {
        headword: input.headword,
        book_word: input.book_word,
        reading: input.reading,
        furigana_plain,
        pron: input.pron,
        pitch: input.pitch,
        gender,
        article,
        inflection_trace: input.inflection_trace,
        unlisted: input.unlisted,
        lang,
        scripts_simp: (!input.scripts_simp.is_empty()).then_some(input.scripts_simp),
        scripts_trad: (!input.scripts_trad.is_empty()).then_some(input.scripts_trad),
        forms: input.forms,
        typed_reading: input.typed_reading,
        typed_definition: input.typed_definition,
        glossaries: input
            .glossaries
            .into_iter()
            .map(|g| anki_template::AnkiGlossEntry {
                dict_title: g.dict_title,
                html_glossaries: g.html_glossaries,
                gloss_tags: g.gloss_tags,
                plain_lines: g.plain_lines,
                plain_brief: g.plain_brief,
            })
            .collect(),
        freqs: input
            .freqs
            .into_iter()
            .map(|f| anki_template::AnkiFreqEntry {
                dict_title: f.dict_title,
                values: f.values.into_iter().map(|v| (v.display, v.value)).collect(),
            })
            .collect(),
        cloze: anki_template::AnkiSentenceCloze {
            prefix: input.cloze_prefix,
            body: input.cloze_body,
            suffix: input.cloze_suffix,
            sentence_byte_range: None,
            multi_span_html: (!input.multi_span_html.is_empty()).then_some(input.multi_span_html),
        },
        book_title: input.book_title,
    }
}

#[uniffi::export]
pub fn anki_expand_template(template: String, mut input: AnkiTemplateInput) -> String {
    let audio = anki_template::AnkiCardMedia {
        word: std::mem::take(&mut input.word_audio_tag),
        sentence: std::mem::take(&mut input.sentence_audio_tag),
        picture: std::mem::take(&mut input.picture_tag),
    };
    let data = card_data(input);
    anki_template::expand_template_for_card(&template, &data, &audio)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anki_expand_template_expands_spanish_gender_and_article() {
        let input = AnkiTemplateInput {
            headword: "casa".into(),
            book_word: "casas".into(),
            reading: String::new(),
            pron: vec!["ˈkasa".into()],
            pitch: Vec::new(),
            gender: "f".into(),
            inflection_trace: "plural".into(),
            unlisted: false,
            lang_code: "es".into(),
            forms: Vec::new(),
            typed_reading: String::new(),
            typed_definition: String::new(),
            glossaries: Vec::new(),
            freqs: Vec::new(),
            cloze_prefix: "En la ".into(),
            cloze_body: "casas".into(),
            cloze_suffix: ".".into(),
            multi_span_html: String::new(),
            scripts_simp: String::new(),
            scripts_trad: String::new(),
            book_title: "Platero y yo".into(),
            word_audio_tag: String::new(),
            sentence_audio_tag: String::new(),
            picture_tag: String::new(),
        };
        let expanded = anki_expand_template("{article} {expression} ({gender})".into(), input);
        assert_eq!(expanded, "la casa (f.)");
    }
}
