//! Kiwi 0.26.0 CoNg morphology through Kiwi's C API (a downloaded
//! library). What the results mean and how they are counted is shared with
//! Android in [`hanstat_analysis::korean`].

pub use hanstat_analysis::korean::*;

use crate::models;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::sync::{Arc, Mutex};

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

const KIWIERR_FAIL: c_int = -1;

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
    clear_error: unsafe extern "C" fn(),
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
                clear_error: function!("kiwi_clear_error"),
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
        if !model.is_cached() {
            return Err(
                "Kiwi Korean analysis model is not downloaded. Download it from Settings → Storage or the Setup Wizard."
                    .to_owned(),
            );
        }
        let dir = model.dir();
        let api = Api::load(&dir.join(libloading::library_filename("kiwi")))?;
        let path = CString::new(dir.to_str().ok_or("Kiwi model path is not UTF-8")?)
            .map_err(|e| e.to_string())?;
        let builder = unsafe { (api.builder)(path.as_ptr(), 1, BUILD_OPTIONS, 0) };
        if builder.is_null() {
            return Err(api.failure("open the CoNg model"));
        }
        let builder = OwnedHandle(builder, api.close_builder);
        let tag = CString::new(USER_WORD_TAG).map_err(|e| e.to_string())?;
        for name in user_words(names) {
            let word = CString::new(name).map_err(|e| e.to_string())?;
            unsafe { (api.clear_error)() };
            let added =
                unsafe { (api.add)(builder.0, word.as_ptr(), tag.as_ptr(), USER_WORD_SCORE) };
            // Kiwi's C API returns KIWIERR_FAIL (-1) without setting `kiwi_error()`
            // when `KiwiBuilder::addWord` finds the form already in the dictionary
            // with the same POS tag and updates its score in place.
            if added < 0 && (added != KIWIERR_FAIL || !unsafe { (api.error)() }.is_null()) {
                return Err(api.failure("add a user word"));
            }
        }
        let handle = unsafe { (api.build)(builder.0, std::ptr::null_mut(), TYPO_COST_THRESHOLD) };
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
        let (input, _, _) = mapped_input(text);
        let locked = self.handle.lock().unwrap_or_else(|e| e.into_inner());
        let opts = Options {
            matching: MATCH_OPTIONS,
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
            let raw = (0..count)
                .map(|i| {
                    let form = (api.form)(result.0, 0, i);
                    let tag = (api.tag)(result.0, 0, i);
                    if form.is_null() || tag.is_null() {
                        return Err(api.failure("read a morpheme"));
                    }
                    Ok(RawMorpheme {
                        form: CStr::from_ptr(form).to_string_lossy().into_owned(),
                        tag: CStr::from_ptr(tag).to_string_lossy().into_owned(),
                        position: (api.position)(result.0, 0, i) as usize,
                        length: (api.length)(result.0, 0, i) as usize,
                        sentence: (api.sentence)(result.0, 0, i),
                    })
                })
                .collect::<Result<Vec<_>, _>>()?;
            morphemes_from_spans(text, raw)
        }
    }
}

/// Lemmas in a learner's Korean field or list entry, in text order.
pub fn field_lemmas(analyzer: &Analyzer, text: &str) -> Result<Vec<String>, String> {
    Ok(analyzer
        .analyze(text)?
        .into_iter()
        .filter_map(|t| t.lemma())
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use unicode_normalization::UnicodeNormalization;

    #[test]
    #[ignore = "requires the pinned Kiwi CoNg model"]
    fn matching_spans_lemmas_sentences_and_curriculum() {
        models::KIWI
            .expect("Kiwi is unavailable on this platform")
            .ensure(&|_, _| {})
            .unwrap();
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
    #[ignore = "requires the pinned Kiwi CoNg model"]
    fn user_words_accepts_existing_proper_nouns_and_duplicates() {
        let model = models::KIWI.expect("Kiwi is unavailable on this platform");
        model.ensure(&|_, _| {}).unwrap();
        // Verify that a built-in default.dict NNP ("가렌") indeed returns
        // KIWIERR_FAIL with no kiwi_error(), which used to break Analyzer::open.
        let dir = model.dir();
        let api = Api::load(&dir.join(libloading::library_filename("kiwi"))).unwrap();
        let path = CString::new(dir.to_str().unwrap()).unwrap();
        let builder = OwnedHandle(
            unsafe { (api.builder)(path.as_ptr(), 1, BUILD_OPTIONS, 0) },
            api.close_builder,
        );
        let existing = CString::new("가렌").unwrap();
        let tag = CString::new(USER_WORD_TAG).unwrap();
        unsafe { (api.clear_error)() };
        let rc = unsafe { (api.add)(builder.0, existing.as_ptr(), tag.as_ptr(), USER_WORD_SCORE) };
        assert_eq!(rc, KIWIERR_FAIL);
        assert!(unsafe { (api.error)() }.is_null());
        drop(builder);

        let nfd_minji: String = "민지".nfd().collect();
        let names = vec![
            "가렌".to_owned(),
            "민지".to_owned(),
            nfd_minji,
            "서울".to_owned(),
            "한국".to_owned(),
            "카르마니아".to_owned(),
            "카르마니아".to_owned(),
        ];
        let analyzer = Analyzer::shared(&names).unwrap();
        let tokens = analyzer
            .analyze("가렌과 민지가 서울에서 카르마니아로 갔다.")
            .unwrap();
        let lemmas: Vec<String> = tokens.iter().filter_map(Morpheme::lemma).collect();
        assert!(lemmas.iter().any(|w| w == "가렌"));
        assert!(lemmas.iter().any(|w| w == "민지"));
        assert!(lemmas.iter().any(|w| w == "서울"));
        assert!(lemmas.iter().any(|w| w == "카르마니아"));
    }
}
