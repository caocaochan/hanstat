//! What the fields of a note type hold, by their names. The name of the note
//! type says nothing: people rename it.

use crate::search;
use crate::store::Role;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A note type that 夜读 knows how to draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Known {
    Lapis,
    Kiku,
    LapisChinese,
    Senren,
    Jpmn,
    Kaishi,
    /// 夜读's own for words.
    Yedu,
    /// 夜读's own for writing practice.
    YeduWrite,
    /// Those every Anki has: Basic, Cloze, Image Occlusion and so on.
    Anki,
}

/// Only letters and digits, small.
fn simple(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Whether the fields are those of a note type we know.
pub fn known(fields: &[String], original: &Value) -> Option<Known> {
    let names: Vec<String> = fields.iter().map(|f| simple(f)).collect();
    let all = |want: &[&str]| want.iter().all(|w| names.iter().any(|n| n == w));
    let lapis = [
        "expression",
        "expressionfurigana",
        "expressionreading",
        "maindefinition",
        "sentence",
        "iswordandsentencecard",
        "pitchposition",
    ];
    if all(&lapis) {
        let kiku = all(&["sentencetranslation", "relatedexpression"]);
        return Some(if kiku { Known::Kiku } else { Known::Lapis });
    }
    // Without readings above the characters and without pitch.
    if all(&[
        "expression",
        "expressionreading",
        "maindefinition",
        "sentence",
        "iswordandsentencecard",
    ]) {
        return Some(Known::LapisChinese);
    }
    if all(&[
        "word",
        "definition",
        "sentencefurigana",
        "pitchpositions",
        "sentencecard",
    ]) {
        return Some(Known::Senren);
    }
    if all(&[
        "key",
        "word",
        "wordreading",
        "primarydefinition",
        "altdisplay",
        "papositions",
    ]) {
        return Some(Known::Jpmn);
    }
    if all(&[
        "word",
        "wordreading",
        "wordmeaning",
        "wordfurigana",
        "sentencemeaning",
    ]) {
        return Some(Known::Kaishi);
    }
    if crate::own::Own::Word.has(fields) {
        return Some(Known::Yedu);
    }
    if crate::own::Own::Write.has(fields) {
        return Some(Known::YeduWrite);
    }
    let stock = original.get("originalStockKind").and_then(Value::as_i64);
    let basic = names == ["front", "back"] || names == ["front", "back", "addreverse"];
    let cloze = names == ["text", "backextra"] || names == ["text", "extra"];
    let picture = all(&["occlusion", "image", "header"]);
    (basic || cloze || picture || (stock.unwrap_or(0) > 0 && fields.len() == 2))
        .then_some(Known::Anki)
}

/// What the names of the fields say, and nothing else.
pub(crate) fn by_name(fields: &[String]) -> Vec<Role> {
    fields.iter().map(|f| role(&simple(f))).collect()
}

/// What each field most likely holds. The first good one gets a role that
/// can be there once; Check fields lets the user change it.
pub fn guess(fields: &[String]) -> Vec<Role> {
    if let Some(own) = crate::own::ALL.iter().find(|o| o.has(fields)) {
        return own.roles();
    }
    let mut roles = by_name(fields);
    // A deck with fields like Front and Back asks for the first one.
    if !roles.contains(&Role::Word) && !roles.contains(&Role::Sentence) {
        if let Some(first) = roles.iter().position(|r| *r == Role::Other) {
            roles[first] = Role::Word;
        }
        if !roles.contains(&Role::Meaning)
            && let Some(next) = roles.iter().position(|r| *r == Role::Other)
        {
            roles[next] = Role::Meaning;
        }
    }
    roles
}

/// Fields whose name says nothing, by what is in them. Only for Check fields,
/// where the user sees it.
pub(crate) fn guess_text(roles: &mut [Role], notes: &[Vec<String>]) {
    let plain = |n: &Vec<String>, i: usize| n.get(i).map_or(String::new(), |f| search::plain(f));
    let word = roles.iter().position(|r| *r == Role::Word);
    for i in 0..roles.len() {
        if roles[i] != Role::Other {
            continue;
        }
        let most = |f: &dyn Fn(&Vec<String>) -> bool| {
            let filled = notes
                .iter()
                .filter(|n| n.get(i).is_some_and(|f| !f.trim().is_empty()));
            let (mut all, mut yes) = (0, 0);
            for n in filled {
                all += 1;
                yes += usize::from(f(n));
            }
            yes * 2 > all
        };
        let holds = |what: &'static str| most(&|n: &Vec<String>| n[i].contains(what));
        let says = |f: &dyn Fn(&str, &str) -> bool| {
            word.is_some_and(|w| most(&|n: &Vec<String>| f(&plain(n, w), &plain(n, i))))
        };
        let found = if holds("<img") {
            Role::Picture
        } else if holds("[sound:") {
            match roles.contains(&Role::WordAudio) {
                false => Role::WordAudio,
                true => Role::SentenceAudio,
            }
        } else if says(&is_sentence_with) {
            Role::Sentence
        } else if says(&is_reading_of) {
            Role::Reading
        } else {
            continue;
        };
        if !roles.contains(&found) {
            roles[i] = found;
        }
    }
}

/// `text` is longer than the word and has it, or most of it: a verb changes
/// at its end.
pub(crate) fn is_sentence_with(word: &str, text: &str) -> bool {
    let letters = word.chars().count();
    let start: String = word
        .chars()
        .take(letters.div_ceil(2).max(2).min(letters))
        .collect();
    letters > 0 && text.chars().count() >= letters + 3 && text.contains(&start)
}

fn is_reading_of(word: &str, text: &str) -> bool {
    let kana = |c: char| matches!(c, '\u{3040}'..='\u{30ff}');
    let han = |c: char| matches!(c as u32, 0x3400..=0x9FFF | 0x20000..=0x3FFFF);
    let marks = "āáǎàēéěèīíǐìōóǒòūúǔùǖǘǚǜ";
    let short = !text.is_empty() && text.chars().count() <= 8 * word.chars().count();
    word.chars().any(han)
        && short
        && !text.chars().any(han)
        && (text.chars().all(kana) || text.to_lowercase().chars().any(|c| marks.contains(c)))
}

fn role(name: &str) -> Role {
    match name {
        "expression" | "word" | "vocab" | "vocabulary" | "vocabularykanji" | "kanji" | "hanzi"
        | "simplified" | "front" | "target" | "targetword" | "term" | "korean" | "chinese"
        | "japanese" => Role::Word,
        "expressionreading"
        | "wordreading"
        | "reading"
        | "wordreadinghiragana"
        | "pinyin"
        | "kana"
        | "pronunciation"
        | "vocabularykana"
        | "zhuyin"
        | "bopomofo" => Role::Reading,
        "expressionfurigana" | "wordfurigana" | "vocabularyfurigana" | "furigana" => Role::Furigana,
        "selectiontext" | "maindefinition" | "definition" | "primarydefinition" | "wordmeaning"
        | "meaning" | "english" | "back" | "translation" | "gloss" | "vocabularyenglish"
        | "definitions" => Role::Meaning,
        "sentence" | "example" | "examplesentence" | "sentencekanji" | "context"
        | "expressionsentence" => Role::Sentence,
        "sentencefurigana" | "sentencereading" | "sentencekana" | "sentencepinyin" => {
            Role::SentenceReading
        }
        "sentencetranslation" | "sentencemeaning" | "sentenceenglish" | "exampletranslation" => {
            Role::Translation
        }
        "picture"
        | "image"
        | "definitionpicture"
        | "primarydefinitionpicture"
        | "screenshot"
        | "pictures" => Role::Picture,
        "expressionaudio" | "wordaudio" | "audio" | "vocabularyaudio" | "sound" => Role::WordAudio,
        "sentenceaudio" | "exampleaudio" => Role::SentenceAudio,
        "pitchposition" | "pitchpositions" | "papositions" | "pitchaccent" | "pitchaccents"
        | "pitch" => Role::Pitch,
        "frequency" | "frequencies" | "frequenciesstylized" => Role::Frequency,
        "glossary" | "secondarydefinition" | "extradefinitions" | "relatedexpression" => {
            Role::Glossary
        }
        "notes" | "additionalnotes" | "miscinfo" | "extra" | "backextra" | "note"
        | "pitchaccentnotes" => Role::Notes,
        "hint" => Role::Hint,
        "freqsort"
        | "frequencysort"
        | "key"
        | "sortfield"
        | "pitchcategories"
        | "dictionarypreference"
        | "pagraphs"
        | "altdisplay" => Role::Hidden,
        "sentencecard" | "audiocard" | "addreverse" => Role::Mode,
        n if n.starts_with("is") && n.ends_with("card") => Role::Mode,
        n if n.starts_with("separate") && n.ends_with("card") => Role::Mode,
        n if n.starts_with("pa") && n.ends_with("card") => Role::Mode,
        _ => Role::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_types_ask_for_their_first_field() {
        let of = |f: &[&str]| guess(&f.iter().map(|f| f.to_string()).collect::<Vec<_>>());
        assert_eq!(of(&["Front", "Back"]), [Role::Word, Role::Meaning]);
        assert_eq!(
            of(&["Question", "Reply", "Notes"]),
            [Role::Word, Role::Meaning, Role::Notes]
        );
        assert_eq!(
            of(&["Sort Field", "Word", "例"]),
            [Role::Hidden, Role::Word, Role::Other]
        );
    }

    #[test]
    fn fields_by_what_is_in_them() {
        let names = [
            "Vorne",
            "Aussprache",
            "English",
            "Beispiel",
            "Bild",
            "Ton",
            "Notiz",
        ];
        let names = names.map(str::to_owned);
        let mut roles = guess(&names);
        let note = |w: &str, r: &str, s: &str| -> Vec<String> {
            let rest = ["to x", s, "<img src=\"a.png\">", "[sound:a.mp3]", ""];
            [w, r].into_iter().chain(rest).map(str::to_owned).collect()
        };
        let notes = [
            note("忘掉", "wàngdiào", "一口下去，忘掉一件烦心事。"),
            note("食べる", "たべる", "パンを食べます。"),
        ];
        guess_text(&mut roles, &notes);
        let want = [
            Role::Word,
            Role::Reading,
            Role::Meaning,
            Role::Sentence,
            Role::Picture,
            Role::WordAudio,
            Role::Other,
        ];
        assert_eq!(roles, want);
    }
}
