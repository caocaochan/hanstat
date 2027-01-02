//! Kiwi 0.26.0 CoNg morphology through Kiwi's C API (a downloaded
//! library). What the results mean and how they are counted is shared with
//! Android in [`hanstat_analysis::korean`].

pub use hanstat_analysis::korean::*;

use crate::models;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Release the resident ~530–640 MB Kiwi CoNg heap after 5 minutes without use
/// (matching Android standard builds).
const KIWI_IDLE_UNLOAD: Duration = Duration::from_secs(300);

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

struct Cached<T> {
    words: Vec<String>,
    instance: Arc<T>,
    last_used: Instant,
}

struct SlotState<T> {
    cached: Option<Cached<T>>,
    /// True while a thread is building a new instance or dropping a replaced/reaped one.
    busy: bool,
    reaper_started: bool,
    #[cfg(test)]
    stopped: bool,
}

struct SingleSlot<T> {
    state: Mutex<SlotState<T>>,
    ready: Condvar,
    idle: Duration,
    reaper_name: &'static str,
}

struct BusyGuard<'a, T> {
    slot: &'a SingleSlot<T>,
    armed: bool,
}

impl<'a, T> BusyGuard<'a, T> {
    fn new(slot: &'a SingleSlot<T>) -> Self {
        Self { slot, armed: true }
    }

    fn disarm(&mut self, st: &mut SlotState<T>) {
        st.busy = false;
        self.armed = false;
        self.slot.ready.notify_all();
    }
}

impl<T> Drop for BusyGuard<'_, T> {
    fn drop(&mut self) {
        if self.armed {
            let mut st = self.slot.state.lock().unwrap_or_else(|e| e.into_inner());
            st.busy = false;
            self.slot.ready.notify_all();
        }
    }
}

impl<T: Send + Sync + 'static> SingleSlot<T> {
    fn new(idle: Duration, reaper_name: &'static str) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(SlotState {
                cached: None,
                busy: false,
                reaper_started: false,
                #[cfg(test)]
                stopped: false,
            }),
            ready: Condvar::new(),
            idle,
            reaper_name,
        })
    }

    fn ensure_reaper(self: &Arc<Self>, st: &mut SlotState<T>) {
        if st.reaper_started || self.idle.is_zero() {
            return;
        }
        st.reaper_started = true;
        let weak = Arc::downgrade(self);
        let _ = std::thread::Builder::new()
            .name(self.reaper_name.into())
            .spawn(move || {
                while let Some(slot) = weak.upgrade() {
                    let mut st = slot.state.lock().unwrap_or_else(|e| e.into_inner());
                    #[cfg(test)]
                    if st.stopped {
                        break;
                    }
                    if st.busy || st.cached.is_none() {
                        st = slot.ready.wait(st).unwrap_or_else(|e| e.into_inner());
                        drop(st);
                        continue;
                    }
                    let elapsed = st
                        .cached
                        .as_ref()
                        .map_or(Duration::ZERO, |c| c.last_used.elapsed());
                    if elapsed >= slot.idle {
                        let still_held = st
                            .cached
                            .as_ref()
                            .is_some_and(|c| Arc::strong_count(&c.instance) > 1);
                        if still_held {
                            if let Some(c) = st.cached.as_mut() {
                                c.last_used = Instant::now();
                            }
                            continue;
                        }
                        st.busy = true;
                        let mut guard = BusyGuard::new(&slot);
                        let old = st.cached.take();
                        drop(st);
                        drop(old);
                        let mut st = slot.state.lock().unwrap_or_else(|e| e.into_inner());
                        guard.disarm(&mut st);
                        continue;
                    }
                    let wait = slot.idle - elapsed;
                    let (g, _) = slot
                        .ready
                        .wait_timeout(st, wait)
                        .unwrap_or_else(|e| e.into_inner());
                    drop(g);
                }
            });
    }

    fn get_or_build(
        self: &Arc<Self>,
        words: Vec<String>,
        check_ready: impl FnOnce() -> Result<(), String>,
        build: impl FnOnce(&[String]) -> Result<T, String>,
    ) -> Result<Arc<T>, String> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        while st.busy {
            st = self.ready.wait(st).unwrap_or_else(|e| e.into_inner());
        }
        if let Some(cached) = st.cached.as_mut()
            && cached.words == words
        {
            cached.last_used = Instant::now();
            return Ok(Arc::clone(&cached.instance));
        }
        check_ready()?;
        st.busy = true;
        let mut guard = BusyGuard::new(self);
        let old = st.cached.take();
        drop(st);
        // Drop the previous ~530–640 MB instance *before* constructing the replacement.
        drop(old);
        let built = Arc::new(build(&words)?);
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.cached = Some(Cached {
            words,
            instance: Arc::clone(&built),
            last_used: Instant::now(),
        });
        self.ensure_reaper(&mut st);
        guard.disarm(&mut st);
        Ok(built)
    }

    fn get_any_or_build(
        self: &Arc<Self>,
        check_ready: impl FnOnce() -> Result<(), String>,
        build_default: impl FnOnce() -> Result<T, String>,
    ) -> Result<Arc<T>, String> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        while st.busy {
            st = self.ready.wait(st).unwrap_or_else(|e| e.into_inner());
        }
        if let Some(cached) = st.cached.as_mut() {
            cached.last_used = Instant::now();
            return Ok(Arc::clone(&cached.instance));
        }
        check_ready()?;
        st.busy = true;
        let mut guard = BusyGuard::new(self);
        drop(st);
        let built = Arc::new(build_default()?);
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.cached = Some(Cached {
            words: Vec::new(),
            instance: Arc::clone(&built),
            last_used: Instant::now(),
        });
        self.ensure_reaper(&mut st);
        guard.disarm(&mut st);
        Ok(built)
    }

    fn try_loaded(&self) -> Option<Arc<T>> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let cached = st.cached.as_mut()?;
        cached.last_used = Instant::now();
        Some(Arc::clone(&cached.instance))
    }

    fn is_loaded(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .cached
            .is_some()
    }

    fn unload(&self) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        while st.busy {
            st = self.ready.wait(st).unwrap_or_else(|e| e.into_inner());
        }
        if st.cached.is_none() {
            return;
        }
        st.busy = true;
        let mut guard = BusyGuard::new(self);
        let old = st.cached.take();
        drop(st);
        drop(old);
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.disarm(&mut st);
    }

    #[cfg(test)]
    fn stop_reaper(&self) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.stopped = true;
        self.ready.notify_all();
    }
}

static SLOT: OnceLock<Arc<SingleSlot<Analyzer>>> = OnceLock::new();

fn slot() -> &'static Arc<SingleSlot<Analyzer>> {
    SLOT.get_or_init(|| SingleSlot::new(KIWI_IDLE_UNLOAD, "kiwi-idle-reaper"))
}

fn check_model_ready() -> Result<models::Model, String> {
    let model = models::KIWI.ok_or("Kiwi is unavailable on this platform")?;
    if !model.is_cached() {
        return Err(
            "Kiwi Korean analysis model is not downloaded. Download it from Settings → Storage or the Setup Wizard."
                .to_owned(),
        );
    }
    Ok(model)
}

impl Analyzer {
    /// Single-slot shared Kiwi analyzer built with normalized `names`.
    /// Rebuilds (dropping the previous instance first) when `names` changes,
    /// and auto-unloads after [`KIWI_IDLE_UNLOAD`] idle.
    pub fn shared(names: &[String]) -> Result<Arc<Self>, String> {
        let words = user_words(names);
        slot().get_or_build(
            words,
            || check_model_ready().map(|_| ()),
            Self::open_canonical,
        )
    }

    /// The currently loaded Kiwi analyzer whatever its user words, or a plain
    /// instance if Kiwi is already downloaded on disk (`None` otherwise; never
    /// downloads). Reuses a named instance instead of evicting it.
    pub fn shared_any() -> Option<Arc<Self>> {
        if !models::KIWI.is_some_and(|m| m.is_cached()) {
            return None;
        }
        slot()
            .get_any_or_build(
                || check_model_ready().map(|_| ()),
                || Self::open_canonical(&[]),
            )
            .ok()
    }

    /// Non-blocking UI-thread lookup: returns the currently resident Kiwi
    /// analyzer without ever waiting on a slow build or allocating.
    pub fn try_loaded() -> Option<Arc<Self>> {
        SLOT.get()?.try_loaded()
    }

    /// Whether a Kiwi instance is currently resident in memory.
    pub fn is_loaded() -> bool {
        SLOT.get().is_some_and(|s| s.is_loaded())
    }

    /// Release the resident Kiwi instance and its loaded native library handle
    /// (~650 MB private memory, including `kiwi.dll`'s internal allocator heap).
    /// Also releases the DLL file lock before model deletion, migration, or exit.
    pub fn unload() {
        if let Some(s) = SLOT.get() {
            s.unload();
        }
    }

    fn open_canonical(words: &[String]) -> Result<Self, String> {
        let model = check_model_ready()?;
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
        for name in words {
            let word = CString::new(name.as_str()).map_err(|e| e.to_string())?;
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

    struct Counter {
        live: std::sync::atomic::AtomicUsize,
        peak: std::sync::atomic::AtomicUsize,
        builds: std::sync::atomic::AtomicUsize,
    }

    impl Counter {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                live: std::sync::atomic::AtomicUsize::new(0),
                peak: std::sync::atomic::AtomicUsize::new(0),
                builds: std::sync::atomic::AtomicUsize::new(0),
            })
        }

        fn make(self: &Arc<Self>, words: &[String]) -> Fake {
            use std::sync::atomic::Ordering;
            self.builds.fetch_add(1, Ordering::SeqCst);
            let now = self.live.fetch_add(1, Ordering::SeqCst) + 1;
            self.peak.fetch_max(now, Ordering::SeqCst);
            Fake {
                counter: Arc::clone(self),
                words: words.to_vec(),
            }
        }
    }

    struct Fake {
        counter: Arc<Counter>,
        words: Vec<String>,
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            self.counter
                .live
                .fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        }
    }

    #[test]
    fn single_slot_replaces_old_before_building_new_and_caches_normalized_keys() {
        use std::sync::atomic::Ordering;
        let c = Counter::new();
        let slot = SingleSlot::<Fake>::new(Duration::ZERO, "test-kiwi-reaper");

        let a = slot
            .get_or_build(user_words(&[]), || Ok(()), |w| Ok(c.make(w)))
            .unwrap();
        assert_eq!(c.live.load(Ordering::SeqCst), 1);
        assert_eq!(c.peak.load(Ordering::SeqCst), 1);
        drop(a);

        // Replacing with names drops the plain instance first -> peak stays 1.
        let b1 = slot
            .get_or_build(
                user_words(&["민지".into(), "韓國".into()]),
                || Ok(()),
                |w| Ok(c.make(w)),
            )
            .unwrap();
        assert_eq!(c.peak.load(Ordering::SeqCst), 1);
        assert_eq!(c.builds.load(Ordering::SeqCst), 2);
        assert_eq!(b1.words, ["韓國", "민지"]);

        // Reversed order + duplicate + whitespace hits the exact same cached instance.
        let b2 = slot
            .get_or_build(
                user_words(&[" 韓國 ".into(), "민지".into(), "민지".into()]),
                || Ok(()),
                |w| Ok(c.make(w)),
            )
            .unwrap();
        assert!(Arc::ptr_eq(&b1, &b2));
        assert_eq!(c.builds.load(Ordering::SeqCst), 2);

        // shared_any reuses the resident named instance without rebuilding.
        let any = slot
            .get_any_or_build(|| Ok(()), || Ok(c.make(&[])))
            .unwrap();
        assert!(Arc::ptr_eq(&b1, &any));
        assert_eq!(c.builds.load(Ordering::SeqCst), 2);

        drop(b1);
        drop(b2);
        drop(any);

        // Replacing with a different name set drops the previous one first -> peak still 1.
        let d = slot
            .get_or_build(user_words(&["가렌".into()]), || Ok(()), |w| Ok(c.make(w)))
            .unwrap();
        assert_eq!(c.peak.load(Ordering::SeqCst), 1);
        assert_eq!(c.builds.load(Ordering::SeqCst), 3);
        drop(d);

        slot.unload();
        assert!(!slot.is_loaded());
        assert_eq!(c.live.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn single_slot_serializes_concurrent_builds_and_try_loaded_never_blocks() {
        use std::sync::atomic::Ordering;
        let c = Counter::new();
        let slot = SingleSlot::<Fake>::new(Duration::ZERO, "test-kiwi-reaper");
        let entered = Arc::new((Mutex::new(false), Condvar::new()));

        let slot1 = Arc::clone(&slot);
        let c1 = Arc::clone(&c);
        let entered1 = Arc::clone(&entered);
        let t1 = std::thread::spawn(move || {
            slot1
                .get_or_build(
                    user_words(&["민지".into()]),
                    || Ok(()),
                    |w| {
                        {
                            let mut flag = entered1.0.lock().unwrap();
                            *flag = true;
                            entered1.1.notify_all();
                        }
                        std::thread::sleep(Duration::from_millis(120));
                        Ok(c1.make(w))
                    },
                )
                .unwrap()
        });

        // Wait until t1 is actively inside the builder.
        {
            let mut flag = entered.0.lock().unwrap();
            while !*flag {
                flag = entered.1.wait(flag).unwrap();
            }
        }

        // UI-thread try_loaded must return None immediately without blocking on t1.
        let start = Instant::now();
        assert!(slot.try_loaded().is_none());
        assert!(start.elapsed() < Duration::from_millis(40));

        // Second concurrent caller for the same key waits for t1 and reuses its build.
        let slot2 = Arc::clone(&slot);
        let c2 = Arc::clone(&c);
        let t2 = std::thread::spawn(move || {
            slot2
                .get_or_build(user_words(&["민지".into()]), || Ok(()), |w| Ok(c2.make(w)))
                .unwrap()
        });

        let a1 = t1.join().unwrap();
        let a2 = t2.join().unwrap();
        assert!(Arc::ptr_eq(&a1, &a2));
        assert_eq!(c.builds.load(Ordering::SeqCst), 1);
        assert_eq!(c.peak.load(Ordering::SeqCst), 1);
        assert!(slot.try_loaded().is_some());
    }

    #[test]
    fn single_slot_recovers_from_error_and_panic() {
        let c = Counter::new();
        let slot = SingleSlot::<Fake>::new(Duration::ZERO, "test-kiwi-reaper");

        let err = slot.get_or_build(vec![], || Ok(()), |_| Err("boom".to_owned()));
        assert!(err.is_err());

        let slot_p = Arc::clone(&slot);
        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
            let _ = slot_p.get_or_build(vec![], || Ok(()), |_| panic!("builder panic"));
        }));
        assert!(panicked.is_err());

        let ok = slot
            .get_or_build(vec![], || Ok(()), |w| Ok(c.make(w)))
            .unwrap();
        assert_eq!(ok.words.len(), 0);
        assert!(slot.is_loaded());
    }

    #[test]
    fn single_slot_idle_reaper_respects_active_arc_and_unloads_when_idle() {
        use std::sync::atomic::Ordering;
        let c = Counter::new();
        let slot = SingleSlot::<Fake>::new(Duration::from_millis(60), "test-kiwi-reaper");

        let held = slot
            .get_or_build(vec![], || Ok(()), |w| Ok(c.make(w)))
            .unwrap();
        // While a caller holds an Arc, the reaper must not evict it.
        std::thread::sleep(Duration::from_millis(120));
        assert!(slot.is_loaded());
        assert_eq!(c.live.load(Ordering::SeqCst), 1);

        // Once the caller drops its Arc, the reaper unloads after the idle window.
        drop(held);
        let deadline = Instant::now() + Duration::from_secs(2);
        while slot.is_loaded() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!slot.is_loaded());
        assert_eq!(c.live.load(Ordering::SeqCst), 0);
        slot.stop_reaper();
    }

    #[test]
    fn single_slot_unload_waits_for_inflight_build() {
        use std::sync::atomic::Ordering;
        let c = Counter::new();
        let slot = SingleSlot::<Fake>::new(Duration::ZERO, "test-kiwi-reaper");
        let entered = Arc::new((Mutex::new(false), Condvar::new()));

        let slot1 = Arc::clone(&slot);
        let c1 = Arc::clone(&c);
        let entered1 = Arc::clone(&entered);
        let t1 = std::thread::spawn(move || {
            let _a = slot1
                .get_or_build(
                    vec![],
                    || Ok(()),
                    |w| {
                        {
                            let mut flag = entered1.0.lock().unwrap();
                            *flag = true;
                            entered1.1.notify_all();
                        }
                        std::thread::sleep(Duration::from_millis(80));
                        Ok(c1.make(w))
                    },
                )
                .unwrap();
        });

        {
            let mut flag = entered.0.lock().unwrap();
            while !*flag {
                flag = entered.1.wait(flag).unwrap();
            }
        }

        slot.unload();
        t1.join().unwrap();
        assert!(!slot.is_loaded());
        assert_eq!(c.live.load(Ordering::SeqCst), 0);
    }

    #[cfg(windows)]
    fn process_memory_mb() -> (f64, f64, f64) {
        #[repr(C)]
        #[derive(Default)]
        struct ProcessMemoryCountersEx {
            cb: u32,
            page_fault_count: u32,
            peak_working_set_size: usize,
            working_set_size: usize,
            quota_peak_paged_pool_usage: usize,
            quota_paged_pool_usage: usize,
            quota_peak_non_paged_pool_usage: usize,
            quota_non_paged_pool_usage: usize,
            pagefile_usage: usize,
            peak_pagefile_usage: usize,
            private_usage: usize,
        }
        unsafe extern "system" {
            fn GetCurrentProcess() -> *mut c_void;
            fn K32GetProcessMemoryInfo(
                process: *mut c_void,
                ppsmemcounters: *mut ProcessMemoryCountersEx,
                cb: u32,
            ) -> i32;
        }
        let mut pmc = ProcessMemoryCountersEx {
            cb: std::mem::size_of::<ProcessMemoryCountersEx>() as u32,
            ..Default::default()
        };
        let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut pmc, pmc.cb) };
        assert_ne!(ok, 0, "K32GetProcessMemoryInfo failed");
        let mb = |b: usize| b as f64 / (1024.0 * 1024.0);
        (
            mb(pmc.working_set_size),
            mb(pmc.peak_working_set_size),
            mb(pmc.private_usage),
        )
    }

    #[test]
    #[ignore = "requires the pinned Kiwi CoNg model"]
    fn single_slot_real_kiwi_replacement_unload_and_library_reload() {
        models::KIWI
            .expect("Kiwi is unavailable on this platform")
            .ensure(&|_, _| {})
            .unwrap();
        Analyzer::unload();
        assert!(!Analyzer::is_loaded());
        #[cfg(windows)]
        let base = process_memory_mb();
        #[cfg(windows)]
        println!(
            "baseline: ws={:.1} MB, peak_ws={:.1} MB, private={:.1} MB",
            base.0, base.1, base.2
        );

        let plain = Analyzer::shared(&[]).unwrap();
        assert!(Analyzer::is_loaded());
        assert!(Analyzer::try_loaded().is_some());
        assert!(!plain.analyze("민지가 책을 읽었다.").unwrap().is_empty());
        #[cfg(windows)]
        {
            let m = process_memory_mb();
            println!(
                "after plain shared(&[]): ws={:.1} MB, peak_ws={:.1} MB, private={:.1} MB",
                m.0, m.1, m.2
            );
        }
        drop(plain);

        let names = vec!["민지".to_owned(), "카르마니아".to_owned()];
        let named = Analyzer::shared(&names).unwrap();
        let any = Analyzer::shared_any().unwrap();
        assert!(Arc::ptr_eq(&named, &any));
        let tokens = named.analyze("민지가 카르마니아로 갔다.").unwrap();
        assert!(
            tokens
                .iter()
                .any(|t| t.lemma().as_deref() == Some("카르마니아"))
        );
        #[cfg(windows)]
        let after_named = {
            let m = process_memory_mb();
            println!(
                "after named replacement: ws={:.1} MB, peak_ws={:.1} MB, private={:.1} MB",
                m.0, m.1, m.2
            );
            m
        };
        drop(any);
        drop(named);

        Analyzer::unload();
        assert!(!Analyzer::is_loaded());
        #[cfg(windows)]
        let after_unload = {
            let m = process_memory_mb();
            println!(
                "after unload(): ws={:.1} MB, peak_ws={:.1} MB, private={:.1} MB",
                m.0, m.1, m.2
            );
            assert!(
                after_named.2 - m.2 >= 500.0,
                "expected unload() to release >= 500 MB private memory (before={:.1}, after={:.1})",
                after_named.2,
                m.2
            );
            m
        };

        // Reload cleanly twice after full FreeLibrary/dlclose.
        for _round in 1..=2 {
            let reloaded = Analyzer::shared(&[]).unwrap();
            assert!(!reloaded.analyze("꽃을 봤어요.").unwrap().is_empty());
            #[cfg(windows)]
            {
                let m = process_memory_mb();
                println!(
                    "after reload #{_round}: ws={:.1} MB, peak_ws={:.1} MB, private={:.1} MB",
                    m.0, m.1, m.2
                );
                assert!(
                    m.1 < 850.0,
                    "expected single-instance peak_ws < 850 MB, got {:.1} MB",
                    m.1
                );
            }
            drop(reloaded);
            Analyzer::unload();
            assert!(!Analyzer::is_loaded());
        }
        #[cfg(windows)]
        {
            let m = process_memory_mb();
            println!(
                "final after unload: ws={:.1} MB, peak_ws={:.1} MB, private={:.1} MB (first unload private={:.1} MB)",
                m.0, m.1, m.2, after_unload.2
            );
            assert!(
                m.2 < 100.0,
                "expected final private memory < 100 MB after unload, got {:.1} MB",
                m.2
            );
        }
    }
}
