//! Kiwi 0.24.1 CoNg morphology. Keep overlap and map UTF-16 offsets back
//! to the original UTF-8, including canonically decomposed Hangul.

use crate::models;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::ops::Range;
use std::sync::{Arc, Mutex};
use unicode_normalization::UnicodeNormalization;
use unicode_segmentation::UnicodeSegmentation;

type Handle = *mut c_void;

#[repr(C)]
struct Options {
    matching: c_int,
    blocklist: Handle,
    open_ending: c_int,
    dialects: c_int,
    dialect_cost: f32,
    typos: Handle,
    typo_threshold: f32,
}

struct Api {
    _library: libloading::Library,
    builder: unsafe extern "C" fn(*const c_char, c_int, c_int, c_int) -> Handle,
    add: unsafe extern "C" fn(Handle, *const c_char, *const c_char, f32) -> c_int,
    build: unsafe extern "C" fn(Handle, Handle, f32) -> Handle,
    close_builder: unsafe extern "C" fn(Handle) -> c_int,
    analyze: unsafe extern "C" fn(Handle, *const u16, c_int, Options, Handle) -> Handle,
    count: unsafe extern "C" fn(Handle, c_int) -> c_int,
    form: unsafe extern "C" fn(Handle, c_int, c_int) -> *const c_char,
    tag: unsafe extern "C" fn(Handle, c_int, c_int) -> *const c_char,
    position: unsafe extern "C" fn(Handle, c_int, c_int) -> c_int,
    length: unsafe extern "C" fn(Handle, c_int, c_int) -> c_int,
    sentence: unsafe extern "C" fn(Handle, c_int, c_int) -> c_int,
    close_result: unsafe extern "C" fn(Handle) -> c_int,
    close: unsafe extern "C" fn(Handle) -> c_int,
    error: unsafe extern "C" fn() -> *const c_char,
}

impl Api {
    fn load(path: &std::path::Path) -> Result<Self, String> {
        // The selected library comes from the verified release archive and
        // stays loaded for the lifetime of every copied function pointer.
        unsafe {
            let library = libloading::Library::new(path)
                .map_err(|e| format!("Cannot load Kiwi from {}: {e}", path.display()))?;
            macro_rules! function {
                ($name:literal) => {
                    *library
                        .get(concat!($name, "\0").as_bytes())
                        .map_err(|e| format!("Kiwi {}: {e}", $name))?
                };
            }
            Ok(Self {
                builder: function!("kiwi_builder_init"),
                add: function!("kiwi_builder_add_word"),
                build: function!("kiwi_builder_build"),
                close_builder: function!("kiwi_builder_close"),
                analyze: function!("kiwi_analyze_w"),
                count: function!("kiwi_res_word_num"),
                form: function!("kiwi_res_form"),
                tag: function!("kiwi_res_tag"),
                position: function!("kiwi_res_position"),
                length: function!("kiwi_res_length"),
                sentence: function!("kiwi_res_sent_position"),
                close_result: function!("kiwi_res_close"),
                close: function!("kiwi_close"),
                error: function!("kiwi_error"),
                _library: library,
            })
        }
    }

    fn failure(&self, action: &str) -> String {
        // Kiwi's error is thread-local and valid until the next API call.
        let error = unsafe { (self.error)() };
        if error.is_null() {
            format!("Kiwi could not {action}")
        } else {
            format!(
                "Kiwi could not {action}: {}",
                unsafe { CStr::from_ptr(error) }.to_string_lossy()
            )
        }
    }
}

struct OwnedHandle(Handle, unsafe extern "C" fn(Handle) -> c_int);

// All calls on a live analyzer are serialized by Analyzer::handle.
unsafe impl Send for OwnedHandle {}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        unsafe { (self.1)(self.0) };
    }
}

pub struct Analyzer {
    handle: Mutex<OwnedHandle>,
    api: Api,
}

#[derive(Debug)]
pub struct Morpheme {
    pub form: String,
    pub tag: String,
    pub bytes: Range<usize>,
    sentence: i32,
}

impl Morpheme {
    pub fn lemma(&self) -> Option<String> {
        match self.tag.split('-').next()? {
            "VV" | "VA" | "VX" | "VCP" | "VCN" => Some(format!("{}다", self.form)),
            "NNG" | "NNP" | "NNB" | "NP" | "NR" | "MM" | "MAG" | "MAJ" | "IC" | "SH" => {
                Some(self.form.clone())
            }
            _ => None,
        }
    }

    pub fn grammar(&self) -> bool {
        self.tag.starts_with(['J', 'E'])
    }
}

impl Analyzer {
    pub fn shared(names: &[String]) -> Result<Arc<Self>, String> {
        if !names.is_empty() {
            return Self::open(names).map(Arc::new);
        }
        static DEFAULT: Mutex<Option<Arc<Analyzer>>> = Mutex::new(None);
        let mut default = DEFAULT.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(analyzer) = &*default {
            return Ok(analyzer.clone());
        }
        let analyzer = Arc::new(Self::open(&[])?);
        *default = Some(analyzer.clone());
        Ok(analyzer)
    }

    fn open(names: &[String]) -> Result<Self, String> {
        let model = models::KIWI.ok_or("Kiwi is unavailable on this platform")?;
        let dir = model.ensure(&|_, _| {})?;
        let api = Api::load(&dir.join(libloading::library_filename("kiwi")))?;
        let path = CString::new(dir.to_str().ok_or("Kiwi model path is not UTF-8")?)
            .map_err(|e| e.to_string())?;
        let builder = unsafe { (api.builder)(path.as_ptr(), 1, 0x40f, 0) };
        if builder.is_null() {
            return Err(api.failure("open the CoNg model"));
        }
        let builder = OwnedHandle(builder, api.close_builder);
        for name in names {
            let name = name.trim();
            if name.is_empty()
                || !name
                    .chars()
                    .any(|c| is_syllable(c) || crate::chars::is_han(c))
            {
                continue;
            }
            let word = CString::new(name.nfc().collect::<String>()).map_err(|e| e.to_string())?;
            let added = unsafe { (api.add)(builder.0, word.as_ptr(), c"NNP".as_ptr(), 10.0) };
            if added < 0 {
                return Err(api.failure("add a user word"));
            }
        }
        let handle = unsafe { (api.build)(builder.0, std::ptr::null_mut(), 2.5) };
        if handle.is_null() {
            return Err(api.failure("build the analyzer"));
        }
        drop(builder);
        Ok(Self {
            handle: Mutex::new(OwnedHandle(handle, api.close)),
            api,
        })
    }

    pub fn analyze(&self, text: &str) -> Result<Vec<Morpheme>, String> {
        if text.trim().is_empty() {
            return Ok(Vec::new());
        }
        let (input, starts, ends) = mapped_input(text);
        let locked = self.handle.lock().unwrap_or_else(|e| e.into_inner());
        let opts = Options {
            // Default normalization and joined derivational affixes except
            // JOIN_NOUN_SUFFIX (0x40000), which also glues the plural suffix
            // -들 onto nouns (애들, 사람들); derivational NNG+XSN pairs are
            // rejoined below without -들.
            matching: 0x81003f | 0x003a0000,
            blocklist: std::ptr::null_mut(),
            open_ending: 0,
            dialects: 0,
            dialect_cost: 3.0,
            typos: std::ptr::null_mut(),
            typo_threshold: 2.5,
        };
        // Read borrowed strings while the result and library are both alive.
        unsafe {
            let api = &self.api;
            let result = (api.analyze)(locked.0, input.as_ptr(), 1, opts, std::ptr::null_mut());
            if result.is_null() {
                return Err(api.failure("analyze the paragraph"));
            }
            let result = OwnedHandle(result, api.close_result);
            let count = (api.count)(result.0, 0);
            if count < 0 {
                return Err(api.failure("read the analysis"));
            }
            let tokens = (0..count)
                .map(|i| {
                    let form = (api.form)(result.0, 0, i);
                    let tag = (api.tag)(result.0, 0, i);
                    let pos = (api.position)(result.0, 0, i) as usize;
                    let len = (api.length)(result.0, 0, i) as usize;
                    let bytes = starts
                        .get(pos)
                        .zip(pos.checked_add(len).and_then(|n| ends.get(n)));
                    let Some((&start, &end)) = bytes.filter(|(start, end)| start <= end) else {
                        return Err("Kiwi returned a span outside the paragraph".to_owned());
                    };
                    if form.is_null() || tag.is_null() {
                        return Err(api.failure("read a morpheme"));
                    }
                    Ok(Morpheme {
                        form: CStr::from_ptr(form).to_string_lossy().into_owned(),
                        tag: CStr::from_ptr(tag).to_string_lossy().into_owned(),
                        bytes: start..end,
                        sentence: (api.sentence)(result.0, 0, i),
                    })
                })
                .collect::<Result<Vec<_>, _>>()?;
            Ok(join_derivational_noun_suffixes(tokens))
        }
    }
}

/// Re-join derivational noun suffixes (`XSN`) onto an immediately preceding
/// common noun (`NNG`) so dictionary compounds like `선생님`, `과학적`, and
/// `세계화` stay whole, while leaving the plural suffix `-들` separate so
/// `애들` / `사람들` / `선생님들` resolve to their base lemma.
fn join_derivational_noun_suffixes(tokens: Vec<Morpheme>) -> Vec<Morpheme> {
    let mut out: Vec<Morpheme> = Vec::with_capacity(tokens.len());
    for token in tokens {
        if token.tag == "XSN"
            && token.form != "들"
            && let Some(prev) = out.last_mut()
            && prev.tag == "NNG"
            && prev.sentence == token.sentence
            && prev.bytes.end == token.bytes.start
        {
            prev.form.push_str(&token.form);
            prev.bytes.end = token.bytes.end;
            continue;
        }
        out.push(token);
    }
    out
}

pub use crate::chars::is_hangul_syllable as is_syllable;

pub const LEVELS: [u8; 6] = [1, 2, 3, 4, 5, 6];

pub fn curriculum_words() -> impl Iterator<Item = (u8, &'static str)> {
    include_str!("../data/Korean-curriculum-words.tsv")
        .lines()
        .filter_map(|line| {
            let (level, rest) = line.split_once('\t')?;
            Some((level.parse().ok()?, rest.split('\t').next()?))
        })
}

pub fn curriculum_level(lemma: &str) -> Option<u8> {
    use std::{collections::HashMap, sync::LazyLock};
    static LEVEL: LazyLock<HashMap<&'static str, u8>> = LazyLock::new(|| {
        let mut levels = HashMap::new();
        for (level, word) in curriculum_words() {
            levels
                .entry(word)
                .and_modify(|previous: &mut u8| *previous = (*previous).min(level))
                .or_insert(level);
        }
        levels
    });
    LEVEL.get(lemma).copied()
}

pub fn grammar_level(form: &str, tag: &str) -> Option<u8> {
    use std::collections::HashMap;
    use std::sync::LazyLock;
    static FORMS: LazyLock<HashMap<(bool, &'static str), u8>> = LazyLock::new(|| {
        let mut forms = HashMap::new();
        for line in include_str!("../data/Korean-curriculum-grammar.tsv").lines() {
            let mut columns = line.split('\t');
            let Some(level) = columns.next().and_then(|v| v.parse::<u8>().ok()) else {
                continue;
            };
            let particle = columns.next() == Some("조사");
            for entry in columns {
                for form in entry.split(',') {
                    let form = form
                        .trim()
                        .trim_start_matches('-')
                        .trim_end_matches(['-', '0', '1', '2', '3', '4', '5', '6', '7', '8', '9']);
                    if !form.is_empty() {
                        forms
                            .entry((particle, form))
                            .and_modify(|l: &mut u8| *l = (*l).min(level))
                            .or_insert(level);
                    }
                }
            }
        }
        forms
    });
    FORMS
        .get(&(tag.starts_with('J'), form.trim_start_matches('-')))
        .copied()
}

/// Common multiword curriculum constructions recognized on adjacent morphemes
/// within a sentence. Match attached endings by POS and allow their allomorphs.
pub fn constructions(tokens: &[Morpheme]) -> impl Iterator<Item = &'static str> + '_ {
    let m =
        |token: &Morpheme, stem: &str, tag: &str| token.form == stem && token.tag.starts_with(tag);
    tokens.iter().enumerate().filter_map(move |(i, a)| {
        let b = tokens.get(i + 1).filter(|b| a.sentence == b.sentence)?;
        let c = tokens.get(i + 2).filter(|c| a.sentence == c.sentence);
        if m(a, "고", "EC") && m(b, "싶", "VX") {
            Some("-고 싶다")
        } else if a.tag == "EC"
            && matches!(a.form.as_str(), "어야" | "아야" | "여야")
            && (m(b, "되", "VV") || m(b, "하", "VV") || m(b, "하", "VX"))
        {
            Some("-어야 되다")
        } else if a.tag == "ETM"
            && matches!(a.form.as_str(), "을" | "ᆯ")
            && m(b, "수", "NNB")
            && c.is_some_and(|c| m(c, "있", "VA") || m(c, "없", "VA"))
        {
            Some("-을 수 있다")
        } else if a.tag == "ETM" && m(b, "것", "NNB") && c.is_some_and(|c| m(c, "같", "VA")) {
            Some("-는 것 같다")
        } else {
            None
        }
    })
}

/// Lemmas in a learner's Korean field or list entry, in text order.
pub fn field_lemmas(analyzer: &Analyzer, text: &str) -> Result<Vec<String>, String> {
    Ok(analyzer
        .analyze(text)?
        .into_iter()
        .filter_map(|t| t.lemma())
        .collect())
}

/// Source extent of each normalized UTF-16 boundary. Within a grapheme a
/// token projects onto the whole original grapheme, never half a surrogate.
fn mapped_input(text: &str) -> (Vec<u16>, Vec<usize>, Vec<usize>) {
    let mut utf16 = Vec::new();
    let mut starts = Vec::new();
    let mut ends = vec![0];
    for (offset, g) in text.grapheme_indices(true) {
        for c in g.nfc() {
            let mut units = [0; 2];
            for &mut unit in c.encode_utf16(&mut units) {
                utf16.push(if unit == 0 { 0xfffd } else { unit });
                starts.push(offset);
                ends.push(offset + g.len());
            }
        }
    }
    starts.push(text.len());
    utf16.push(0);
    (utf16, starts, ends)
}

/// Kiwi can carry Hanja after sentence punctuation into the previous
/// sentence. Put a whitespace-separated Hanja run and its particles back
/// with the following sentence when the model split between them.
pub fn sentence_starts(text: &str, tokens: &[Morpheme]) -> Vec<usize> {
    let mut starts = Vec::new();
    for (i, token) in tokens.iter().enumerate() {
        if i == 0 || tokens[i - 1].sentence != token.sentence {
            let mut start = token.bytes.start;
            if let Some(prev) = i.checked_sub(1).and_then(|j| tokens.get(j))
                && prev.tag == "SH"
                && prev.bytes.end == start
                && token.grammar()
                && i >= 2
                && tokens[i - 2].tag == "SF"
                && text
                    .get(tokens[i - 2].bytes.end..prev.bytes.start)
                    .is_some_and(|gap| !gap.is_empty() && gap.chars().all(char::is_whitespace))
            {
                start = prev.bytes.start;
            }
            if starts.last().is_none_or(|&old| old < start) {
                starts.push(start);
            }
        }
    }
    starts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires the pinned Kiwi CoNg model"]
    fn matching_spans_lemmas_sentences_and_curriculum() {
        let analyzer = Analyzer::shared(&[]).unwrap();
        let text = "민지가 책을 읽었다. 韓國에서 왔다. 같이 가고 싶어요.";
        let tokens = analyzer.analyze(text).unwrap();
        let starts = sentence_starts(text, &tokens);
        assert_eq!(
            starts,
            [0, text.find("韓國").unwrap(), text.find("같이").unwrap()]
        );
        let words = tokens
            .iter()
            .filter_map(Morpheme::lemma)
            .collect::<Vec<_>>();
        assert!(words.iter().any(|w| w == "읽다"));
        assert!(words.iter().any(|w| w == "민지"));
        assert_eq!(constructions(&tokens).collect::<Vec<_>>(), ["-고 싶다"]);
        assert_eq!(grammar_level("-고 싶다", "construction"), Some(1));

        let nfd: String = "😀 꽃을 봤어요".nfd().collect();
        let tokens = analyzer.analyze(&nfd).unwrap();
        let word = tokens
            .iter()
            .find(|t| t.lemma().as_deref() == Some("꽃"))
            .unwrap();
        assert_eq!(word.bytes.start, "😀 ".len());
        assert_eq!(nfd[word.bytes.clone()].nfc().collect::<String>(), "꽃");
        assert!(tokens.iter().all(|t| nfd.get(t.bytes.clone()).is_some()));

        // Plural -들 stays separate while derivational noun suffixes rejoin.
        let plural = analyzer
            .analyze("애들 사람들 선생님 선생님들 과학적 세계화")
            .unwrap();
        let plural_lemmas: Vec<String> = plural.iter().filter_map(Morpheme::lemma).collect();
        assert_eq!(
            plural_lemmas,
            ["애", "사람", "선생님", "선생님", "과학적", "세계화"]
        );
    }

    #[test]
    fn join_derivational_suffixes_keeps_plural_separate() {
        let m = |form: &str, tag: &str, bytes: Range<usize>, sentence: i32| Morpheme {
            form: form.into(),
            tag: tag.into(),
            bytes,
            sentence,
        };
        let joined = join_derivational_noun_suffixes(vec![
            m("애", "NNG", 0..3, 0),
            m("들", "XSN", 3..6, 0),
            m("선생", "NNG", 7..13, 0),
            m("님", "XSN", 13..16, 0),
            m("들", "XSN", 16..19, 0),
            m("민지", "NNP", 20..26, 0),
            m("님", "XSN", 26..29, 0),
            m("과학", "NNG", 30..36, 0),
            m("적", "XSN", 36..39, 0),
        ]);
        let lemmas: Vec<_> = joined
            .iter()
            .filter_map(|t| Some((t.lemma()?, t.bytes.clone())))
            .collect();
        assert_eq!(
            lemmas,
            [
                ("애".into(), 0..3),
                ("선생님".into(), 7..16),
                ("민지".into(), 20..26),
                ("과학적".into(), 30..39),
            ]
        );
    }
}
