//! `ComicInfo.xml`, the details other comic programs write into a file
//! (<https://github.com/anansi-project/comicinfo>).

use hanstat_reading_core::lang::Lang;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Info {
    pub title: Option<String>,
    pub series: Option<String>,
    /// The issue or chapter; not always a number.
    pub number: Option<String>,
    pub volume: Option<String>,
    pub lang: Option<Lang>,
    pub right_to_left: bool,
    /// Who wrote it, else who drew it.
    pub author: Option<String>,
}

/// `None` when it is not readable XML: the comic opens without it.
pub fn parse(bytes: &[u8]) -> Option<Info> {
    let text = decode(bytes)?;
    // Documents with a DTD are refused, so entities cannot blow up.
    let doc = roxmltree::Document::parse(text.trim_start_matches('\u{feff}')).ok()?;
    let field = |name: &str| {
        doc.root_element()
            .children()
            .find(|n| n.tag_name().name().eq_ignore_ascii_case(name))
            .and_then(|n| n.text())
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(|t| t.chars().take(300).collect::<String>())
    };
    Some(Info {
        title: field("Title"),
        series: field("Series"),
        number: field("Number"),
        // -1 is the format's "not set".
        volume: field("Volume").filter(|v| v != "-1"),
        author: field("Writer").or_else(|| field("Penciller")),
        lang: field("LanguageISO").and_then(|l| language(&l)),
        right_to_left: field("Manga").is_some_and(|m| m.eq_ignore_ascii_case("YesAndRightToLeft")),
    })
}

/// `zh`, `zh-Hant`, `ja_JP`.
pub(crate) fn language(tag: &str) -> Option<Lang> {
    let base = tag.split(['-', '_']).next().unwrap_or(tag);
    Lang::from_code(&base.to_ascii_lowercase())
}

fn decode(bytes: &[u8]) -> Option<String> {
    let utf16 = |unit: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| unit(*c))
            .collect();
        String::from_utf16(&units).ok()
    };
    match bytes {
        [0xFF, 0xFE, ..] => utf16(u16::from_le_bytes),
        [0xFE, 0xFF, ..] => utf16(u16::from_be_bytes),
        _ => std::str::from_utf8(bytes).ok().map(str::to_owned),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_matters_and_survives_the_rest() {
        let xml = r#"<?xml version="1.0" encoding="utf-8"?>
<ComicInfo xmlns:xsd="http://www.w3.org/2001/XMLSchema">
  <Series> 山の本 </Series><Number>3</Number><Volume>-1</Volume>
  <LanguageISO>ja-JP</LanguageISO><Manga>YesAndRightToLeft</Manga><Title></Title>
</ComicInfo>"#;
        let info = parse(xml.as_bytes()).unwrap();
        assert_eq!(info.series.as_deref(), Some("山の本"));
        assert_eq!(info.number.as_deref(), Some("3"));
        assert_eq!((info.title, info.volume), (None, None));
        assert_eq!(info.lang, Some(Lang::Ja));
        assert!(info.right_to_left);

        let wide: Vec<u8> = "\u{feff}<ComicInfo><Title>x</Title></ComicInfo>"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert_eq!(parse(&wide).unwrap().title.as_deref(), Some("x"));
        assert_eq!(parse(b"<ComicInfo><Title>x"), None);
        assert_eq!(parse(b"<!DOCTYPE a [<!ENTITY b 'c'>]><a>&b;</a>"), None);
        assert_eq!(parse(&[0xFF]), None);
    }
}
