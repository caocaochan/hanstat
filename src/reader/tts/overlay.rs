//! Read EPUB 3 media overlays from the book's own files.

use super::audio;
use super::duchinese::{DecodedChapter, TimedSentence};
use crate::reader::{
    epub::{self, Epub},
    tree::Chapter,
};
use std::collections::HashMap;
use std::ops::Range;

struct Clip {
    range: Range<u32>,
    file: String,
    begin: f64,
    end: Option<f64>,
}

fn time(value: &str) -> Option<f64> {
    let value = value.strip_prefix("npt=").unwrap_or(value);
    let seconds = if let Some(n) = value.strip_suffix("ms") {
        n.parse::<f64>().ok()? / 1000.0
    } else {
        value
            .strip_suffix('s')
            .unwrap_or(value)
            .split(':')
            .try_fold(0.0, |sum, n| Some(sum * 60.0 + n.parse::<f64>().ok()?))?
    };
    (seconds.is_finite() && seconds >= 0.0).then_some(seconds)
}

fn clips(epub: &Epub, spine: usize, chapter: &Chapter) -> Option<Vec<Clip>> {
    let page = epub.spine.get(spine)?;
    let smil = epub.overlays.get(page)?;
    let timing = epub.read_text(smil)?;
    let markup = epub.read_text(page)?;
    let timing = roxmltree::Document::parse(&timing).ok()?;
    let markup = roxmltree::Document::parse_with_options(&markup, epub::xml_opts()).ok()?;
    let base = epub::dir_of(smil);
    let chars: Vec<_> = chapter
        .chars
        .iter()
        .copied()
        .enumerate()
        .filter(|&(_, c)| c != '\0' && !c.is_whitespace())
        .collect();
    let mut at = 0;
    let mut out = Vec::new();
    for par in timing
        .descendants()
        .filter(|n| n.has_tag_name(("http://www.w3.org/ns/SMIL", "par")))
    {
        let text = par.children().find(|n| n.tag_name().name() == "text")?;
        let (html, id) = text.attribute("src")?.split_once('#')?;
        if epub::resolve(base, html) != *page {
            return None;
        }
        let element = markup
            .descendants()
            .find(|n| n.attribute("id") == Some(id))?;
        let spoken: Vec<_> = element
            .descendants()
            .filter(|n| n.is_text())
            .filter_map(|n| n.text())
            .flat_map(str::chars)
            .filter(|c| !c.is_whitespace())
            .collect();
        if spoken.is_empty() {
            continue;
        }
        let start = at
            + chars[at..]
                .windows(spoken.len())
                .position(|window| window.iter().map(|(_, c)| c).eq(spoken.iter()))?;
        at = start + spoken.len();
        let range = chars[start].0 as u32..(chars[at - 1].0 + 1) as u32;
        let audio = par.children().find(|n| n.tag_name().name() == "audio")?;
        let file = epub::resolve(base, audio.attribute("src")?);
        let begin = audio.attribute("clipBegin").map_or(Some(0.0), time)?;
        let end = match audio.attribute("clipEnd") {
            Some(end) => Some(time(end)?),
            None => None,
        };
        if end.is_some_and(|end| end <= begin) {
            return None;
        }
        out.push(Clip {
            range,
            file,
            begin,
            end,
        });
    }
    (!out.is_empty()).then_some(out)
}

pub(super) fn prepare(
    epub: &Epub,
    spine: usize,
    chapter: &Chapter,
) -> Option<(Vec<TimedSentence>, DecodedChapter)> {
    let clips = clips(epub, spine, chapter)?;
    let rate = 24_000;
    let mut files = HashMap::new();
    let mut samples = Vec::new();
    let mut timed = Vec::new();
    let mut cuts = Vec::new();
    for clip in clips {
        let (pcm, source_rate) = match files.entry(clip.file) {
            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::hash_map::Entry::Vacant(e) => {
                let bytes = epub.read(e.key())?;
                e.insert(audio::decode_mp3(bytes).ok()?)
            }
        };
        let as_sample = |secs: f64| (secs * f64::from(*source_rate)).round() as usize;
        let start = as_sample(clip.begin);
        let end = clip.end.map_or(pcm.len(), as_sample).min(pcm.len());
        if start >= end {
            return None;
        }
        timed.push(TimedSentence {
            range: clip.range,
            start_secs: samples.len() as f64 / f64::from(rate),
        });
        let begin = samples.len();
        samples.extend(audio::resample(&pcm[start..end], *source_rate, rate));
        cuts.push(begin..samples.len());
    }
    Some((timed, DecodedChapter::with_cuts(samples, rate, cuts)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires an original Duru EPUB in HANSTAT_TEST_DURU_EPUB"]
    fn original_duru_narration_matches_reader_ranges() {
        let path = std::path::PathBuf::from(std::env::var_os("HANSTAT_TEST_DURU_EPUB").unwrap());
        let epub = Epub::open(&path).unwrap();
        assert!(epub.korean);
        let mut sheets = crate::reader::tree::SheetCache::default();
        let mut total = 0;
        for (i, href) in epub.spine.iter().enumerate() {
            if !epub.overlays.contains_key(href) {
                continue;
            }
            let ch = crate::reader::tree::build(&epub, href, &mut sheets);
            if ch.han_len == 0 {
                continue;
            }
            let (timed, decoded) = prepare(&epub, i, &ch).unwrap_or_else(|| panic!("{href}"));
            assert!(!timed.is_empty());
            for (j, sentence) in timed.iter().enumerate() {
                let text: String = ch.chars
                    [sentence.range.start as usize..sentence.range.end as usize]
                    .iter()
                    .collect();
                assert!(
                    text.chars().any(hanstat::korean::is_syllable),
                    "{href}: {text:?}"
                );
                assert!(!decoded.slice(j).is_empty());
                total += 1;
            }
        }
        assert!(total >= 10);
    }
}
