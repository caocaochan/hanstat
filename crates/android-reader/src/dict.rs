//! Yomitan dictionaries for the reader's popup: the desktop's engine
//! (`hanstat_dict`: import, store, lookup by language), with the popup's
//! styled glossary lines ([`crate::gloss`]) on top. Dictionaries imported by
//! older Android releases are moved into it on the first open
//! ([`crate::dict_legacy`]).

use hanstat_dict::lookup::{Engine, Group, JaHint, Lookup};
use hanstat_dict::{format, import, manage};
use hanstat_reading_core::lang::Lang;
use std::collections::HashSet;
#[cfg(unix)]
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

/// Entries one lookup returns (the popup's first screen and a little more).
const MAX_LOOKUP_GROUPS: usize = 6;

/// Senses styled in the lookup call itself (about the first screen of the
/// popup). Styling and sending every sense's spans tripled the time of a
/// Chinese lookup over 11 dictionaries (Pixel 8 Pro: 18 ms, then 7.1; Korean
/// costs ~1 ms per styled sense: 6.4 ms with none, 9.2 with 3).
const EAGER_STYLED_SENSES: usize = 3;

#[derive(thiserror::Error, Debug, uniffi::Error)]
pub enum DictError {
    #[error("{detail}")]
    Failed { detail: String },
}

impl DictError {
    fn msg(s: impl Into<String>) -> Self {
        Self::Failed { detail: s.into() }
    }
}

impl From<String> for DictError {
    fn from(s: String) -> Self {
        Self::msg(s)
    }
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct DefaultDictInfo {
    pub id: String,
    pub title: String,
    pub language_label: String,
    pub subtitle: String,
    pub url: String,
    pub match_tokens: Vec<String>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct RemoteDictIndex {
    pub revision: String,
    pub download_url: Option<String>,
}

#[uniffi::export]
pub fn dict_is_revision_newer(installed: String, remote: String) -> bool {
    hanstat_dict::revision::is_newer(&installed, &remote)
}

#[uniffi::export]
pub fn dict_parse_remote_index(
    raw_json: String,
    https_only: bool,
) -> Result<RemoteDictIndex, DictError> {
    let parsed = hanstat_dict::revision::parse_remote_index(&raw_json, https_only)?;
    Ok(RemoteDictIndex {
        revision: parsed.revision,
        download_url: parsed.download_url,
    })
}

#[uniffi::export]
pub fn dict_default_specs() -> Vec<DefaultDictInfo> {
    hanstat_dict::defaults::ALL
        .iter()
        .map(|d| DefaultDictInfo {
            id: d.id.to_owned(),
            title: d.title.to_owned(),
            language_label: d.lang.spec().name.to_owned(),
            subtitle: d.subtitle.to_owned(),
            url: d.url.to_owned(),
            match_tokens: d.match_tokens.iter().map(|s| (*s).to_owned()).collect(),
        })
        .collect()
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct DictInfo {
    pub id: String,
    pub title: String,
    pub revision: String,
    pub author: String,
    pub source_language: String,
    pub effective_language: String,
    /// User-chosen language override tag (`"zh"`, `"ko"`, `"ja"`, `"en"`, `"de"`, `"fr"`, `"es"`), or `""` when automatic.
    pub language_override: String,
    pub kind_label: String,
    pub index_url: String,
    pub download_url: String,
    pub enabled: bool,
    pub collapsed: bool,
    pub position: u32,
    pub term_count: u32,
    pub freq_count: u32,
    pub ipa_count: u32,
    pub pitch_count: u32,
    pub kanji_count: u32,
    pub max_len: u32,
    pub bytes: u64,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct DictSense {
    pub dictionary_id: String,
    pub dictionary_title: String,
    pub reading: String,
    pub tags: String,
    /// Plain lines, for Anki and text uses.
    pub glosses: Vec<String>,
    /// Rich Anki-safe structured-content HTML (links stripped, images removed).
    pub anki_html: String,
    /// The same glossary with its look, for the popup. With `deferred` set
    /// these are only the lines outside closed folds (empty past the first
    /// senses, which are styled up front).
    pub lines: Vec<crate::gloss::GlossLine>,
    pub score: i32,
    /// Where the glossary sits, for `DictionaryEngine::gloss_lines` once the
    /// sense scrolls into view.
    pub deferred: Option<GlossRef>,
    /// Glossary slot for on-demand Anki HTML rendering (`DictionaryEngine::anki_html`).
    pub gloss_ref: Option<GlossRef>,
}

/// On-demand card-ready glossary HTML and clean plain lines for one sense.
#[derive(Clone, Debug, Default, uniffi::Record)]
pub struct AnkiSenseGloss {
    pub html: String,
    pub plain_lines: Vec<String>,
}

/// A sense's glossary in its dictionary's store: `block` is its slot there
/// (`offset` and `len` are unused, kept for the Kotlin side's cache key).
#[derive(Clone, Debug, PartialEq, Eq, Hash, uniffi::Record)]
pub struct GlossRef {
    pub dictionary_id: String,
    pub block: u32,
    pub offset: u32,
    pub len: u32,
    /// The word it defines, where it stands under another word's entry
    /// (`hanstat_dict::lookup::Gloss::base`).
    pub base: Option<String>,
}

impl GlossRef {
    /// Its glossary as the lookup gave it.
    fn json(&self, engine: &mut hanstat_dict::lookup::Engine, dict: usize) -> Option<String> {
        let json = engine.glossary(dict, self.block)?;
        Some(match &self.base {
            Some(word) => crate::gloss::with_base_word(&json, word),
            None => json,
        })
    }
}

/// One short meaning out of a word's definitions, for a list of words.
#[uniffi::export]
pub fn dict_first_sense(definitions: Vec<String>) -> String {
    crate::gloss::first_sense(&definitions)
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct DictFreqBadge {
    pub dictionary_title: String,
    pub display: String,
    pub value: i32,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct DictKanjiEntry {
    pub character: String,
    pub dictionary_title: String,
    pub onyomi: Vec<String>,
    pub kunyomi: Vec<String>,
    pub tags: Vec<String>,
    pub meanings: Vec<String>,
    pub stats: Vec<String>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct DictLookupGroup {
    pub term: String,
    /// What the word is marked known, saved and counted as: its dictionary
    /// form, or the text of a Chinese book (desktop `Group::marked_as`).
    pub vocab_word: String,
    /// The form the text has, marked instead where every form counts apart.
    pub form: String,
    /// The word as the text writes it.
    pub written: String,
    /// The book's word, which no dictionary has.
    pub unlisted: bool,
    /// Korean and Japanese: the endings taken off to reach `term`, outermost
    /// first (먹었어요: -아/어요, -았/었-). Chinese: how a word written
    /// apart or doubled was found.
    pub trace: Vec<String>,
    pub matched_length: u32,
    pub readings: Vec<String>,
    pub pronunciations: Vec<String>,
    /// Japanese: pitch accents, downstep positions (0: 平板).
    pub pitch: Vec<u8>,
    pub freqs: Vec<DictFreqBadge>,
    pub senses: Vec<DictSense>,
    /// The headword's other written forms (Traditional / Simplified) its
    /// dictionaries name, shown under it; their lines leave the glossaries.
    pub forms: Vec<String>,
    /// Kanji dictionary entries for characters in `term` (when kanji dictionaries are installed).
    pub kanji: Vec<DictKanjiEntry>,
    /// German/French grammatical gender: `"m"`, `"f"`, `"n"`, or `""`.
    pub gender: String,
    /// Additional UTF-16 `(start, end)` highlight pairs in the source paragraph (e.g. detached German separable verb particle).
    pub extra_spans_utf16: Vec<u32>,
}

/// Result of a nested/in-popup dictionary lookup, including the matched language tag
/// (`"zh"`, `"ko"`, `"ja"`, `"en"`, `"de"`, `"fr"`, `"es"`) for bilingual gloss fallback.
#[derive(Clone, Debug, uniffi::Record)]
pub struct DictPopupLookupResult {
    pub groups: Vec<DictLookupGroup>,
    pub resolved_lang: String,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct KoConjugationStep {
    pub from: String,
    pub to: String,
    pub label: String,
    pub mechanical: bool,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct KoGrammarDictGloss {
    pub dict_title: String,
    pub headword: String,
    pub summary: String,
    pub query: String,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct KoGrammarNote {
    pub label: String,
    pub category: String,
    pub short_gloss: String,
    pub explanation: String,
    pub nikl_level: Option<u8>,
    pub dict_glosses: Vec<KoGrammarDictGloss>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct KoGrammarExplanation {
    pub surface: String,
    pub headword: String,
    pub steps: Vec<KoConjugationStep>,
    pub notes: Vec<KoGrammarNote>,
}

/// Offline-only Korean conjugation and grammar breakdown (without installed
/// dictionary excerpts), used as a fallback in previews or tests.
#[uniffi::export]
pub fn explain_korean_grammar_offline(
    surface: String,
    headword: String,
    trace: Vec<String>,
) -> KoGrammarExplanation {
    let refs: Vec<&str> = trace.iter().map(String::as_str).collect();
    let base = hanstat_reading_core::ko_grammar::explain(&surface, &headword, &refs);
    KoGrammarExplanation {
        surface: base.surface,
        headword: base.headword,
        steps: base
            .steps
            .into_iter()
            .map(|s| KoConjugationStep {
                from: s.from,
                to: s.to,
                label: s.label,
                mechanical: s.mechanical,
            })
            .collect(),
        notes: base
            .notes
            .into_iter()
            .map(|n| KoGrammarNote {
                label: n.label,
                category: n.category,
                short_gloss: n.short_gloss,
                explanation: n.explanation,
                nikl_level: n.nikl_level,
                dict_glosses: Vec::new(),
            })
            .collect(),
    }
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct JaPitchContour {
    pub downstep: u8,
    pub pattern_name: String,
    pub morae: Vec<String>,
    pub high: Vec<bool>,
}

#[uniffi::export]
pub fn ja_pitch_contour(reading: String, downstep: u8) -> JaPitchContour {
    let morae: Vec<String> = hanstat_reading_core::ja::morae(&reading)
        .into_iter()
        .map(str::to_owned)
        .collect();
    let count = morae.len();
    let d = downstep as usize;
    let high: Vec<bool> = (0..count)
        .map(|i| match d {
            0 => i > 0,
            1 => i == 0,
            n => i > 0 && i < n,
        })
        .collect();
    let pattern_name = if count == 0 {
        String::new()
    } else if d == 0 {
        "平板".to_owned()
    } else if d == 1 {
        "頭高".to_owned()
    } else if d == count {
        "尾高".to_owned()
    } else {
        "中高".to_owned()
    };
    JaPitchContour {
        downstep,
        pattern_name,
        morae,
        high,
    }
}

/// The loaded (enabled) dictionaries and their parsed style sheets.
struct Loaded {
    engine: Engine,
    sheets: Vec<Arc<crate::gloss::Sheet>>,
    book_lang: Lang,
    freq_sort: Option<String>,
}

impl Loaded {
    fn load(root: &Path, book_lang: Lang, freq_sort: Option<String>) -> Loaded {
        let (mut engine, _errors) = Engine::load(root, freq_sort.as_deref());
        engine.set_book_lang(book_lang);
        let sheets = engine
            .dicts
            .iter()
            .map(|d| Arc::new(crate::gloss::Sheet::parse(&d.styles)))
            .collect();
        Loaded {
            engine,
            sheets,
            book_lang,
            freq_sort,
        }
    }

    fn position(&self, id: &str) -> Option<usize> {
        self.engine.dicts.iter().position(|d| d.id == id)
    }
}

/// A frequency dictionary as a list file.
#[derive(Clone, Debug, uniffi::Record)]
pub struct RankList {
    pub name: String,
    pub numbers: String,
    pub text: String,
}

#[derive(uniffi::Object)]
pub struct DictionaryEngine {
    root: PathBuf,
    loaded: Mutex<Loaded>,
}

impl DictionaryEngine {
    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    pub(crate) fn unload(&self, id: &str) {
        self.loaded.lock().unwrap().engine.unload(&[id.to_owned()]);
    }
}

#[uniffi::export]
impl DictionaryEngine {
    #[uniffi::constructor]
    pub fn open(root_dir: String) -> Result<Self, DictError> {
        let root = PathBuf::from(root_dir);
        std::fs::create_dir_all(&root).map_err(|e| DictError::msg(e.to_string()))?;
        manage::recover(&root);
        if crate::dict_legacy::pending(&root) {
            crate::dict_legacy::migrate(&root);
        }
        Ok(Self {
            loaded: Mutex::new(Loaded::load(&root, Lang::Zh, None)),
            root,
        })
    }

    /// Sort lookup groups by this frequency dictionary's ID (or title) BEFORE
    /// truncating to `MAX_LOOKUP_GROUPS` (matching desktop `Engine::load(root, freq_sort)`).
    pub fn set_freq_sort(&self, dict_id: Option<String>) {
        let normalized = dict_id.and_then(|s| {
            let t = s.trim();
            (!t.is_empty()).then(|| t.to_owned())
        });
        let lang = {
            let l = self.loaded.lock().unwrap();
            if l.freq_sort == normalized {
                return;
            }
            l.book_lang
        };
        let rebuilt = Loaded::load(&self.root, lang, normalized.clone());
        let mut l = self.loaded.lock().unwrap();
        if l.freq_sort != normalized {
            *l = rebuilt;
        }
    }

    pub fn rank_list(&self, id: String) -> Result<RankList, DictError> {
        let (name, numbers, text) = manage::rank_list(&self.root, &id)?;
        Ok(RankList {
            name,
            numbers: numbers.to_owned(),
            text,
        })
    }

    pub fn set_collapsed(&self, id: String, collapsed: bool) -> Result<Vec<DictInfo>, DictError> {
        manage::set_collapsed(&self.root, &id, collapsed)?;
        Ok(self.list())
    }

    /// Manually assign a dictionary to a language (`"zh"`, `"ko"`, `"ja"`, `"en"`,
    /// `"de"`, `"fr"`, `"es"`), or pass `None` / `""` to return to automatic detection.
    pub fn set_language(
        &self,
        id: String,
        code: Option<String>,
    ) -> Result<Vec<DictInfo>, DictError> {
        let parsed = match code.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            None => None,
            Some(c) => Some(
                Lang::from_code(c)
                    .or_else(|| Lang::from_name(c))
                    .ok_or_else(|| DictError::msg(format!("Unknown language: {c}")))?,
            ),
        };
        manage::set_language(&self.root, &id, parsed, |id| {
            self.loaded.lock().unwrap().engine.unload(&[id.to_owned()]);
            Ok(())
        })?;
        self.reload();
        Ok(self.list())
    }

    /// The open book's language ("zh", "ko", "ja"): text that could be
    /// Chinese or Japanese (kanji) is looked up as this.
    pub fn set_book_language(&self, code: String) {
        let lang = Lang::from_code(&code).unwrap_or(Lang::Zh);
        let mut l = self.loaded.lock().unwrap();
        l.book_lang = lang;
        l.engine.set_book_lang(lang);
    }

    pub fn list(&self) -> Vec<DictInfo> {
        let loaded_langs: std::collections::HashMap<String, Lang> = {
            let l = self.loaded.lock().unwrap();
            l.engine
                .dicts
                .iter()
                .map(|d| (d.id.clone(), d.lang))
                .collect()
        };
        manage::list(&self.root)
            .into_iter()
            .enumerate()
            .filter_map(|(i, (e, m))| {
                m.map(|m| {
                    let lang =
                        manage::resolved_lang(&self.root, &e, &m, loaded_langs.get(&e.id).copied());
                    info(&e, &m, i, lang)
                })
            })
            .collect()
    }

    pub fn set_enabled(&self, id: String, enabled: bool) -> Result<Vec<DictInfo>, DictError> {
        manage::edit_manifest(&self.root, |m| {
            if let Some(d) = m.dicts.iter_mut().find(|d| d.id == id) {
                d.enabled = enabled;
            }
        })?;
        self.reload();
        Ok(self.list())
    }

    pub fn move_dictionary(&self, id: String, delta: i32) -> Result<Vec<DictInfo>, DictError> {
        manage::edit_manifest(&self.root, |m| {
            if let Some(pos) = m.dicts.iter().position(|d| d.id == id) {
                let target = pos as isize + delta as isize;
                if target >= 0 && (target as usize) < m.dicts.len() {
                    let item = m.dicts.remove(pos);
                    m.dicts.insert(target as usize, item);
                }
            }
        })?;
        self.reload();
        Ok(self.list())
    }

    pub fn remove(&self, id: String) -> Result<Vec<DictInfo>, DictError> {
        {
            let mut l = self.loaded.lock().unwrap();
            l.engine.unload(std::slice::from_ref(&id));
            manage::delete(&self.root, &id)?;
        }
        self.reload();
        Ok(self.list())
    }

    pub fn apply_synced_config(
        &self,
        ordered_titles: Vec<String>,
        enabled_titles: Option<Vec<String>>,
    ) -> Result<Vec<DictInfo>, DictError> {
        let apply_order = !ordered_titles.is_empty();
        let apply_enabled = enabled_titles.is_some();
        manage::apply_synced_config(
            &self.root,
            &ordered_titles,
            enabled_titles.as_deref(),
            apply_order,
            apply_enabled,
        )?;
        self.reload();
        Ok(self.list())
    }

    pub fn import_zip(&self, zip_path: String) -> Result<DictInfo, DictError> {
        self.install(Path::new(&zip_path), None)
    }

    /// Install a new revision of dictionary `id` from `zip_path`. It keeps its
    /// id, place in the order and on/off state (an import of a renamed title,
    /// such as `CC-CEDICT [2026-12-10]`, would otherwise go to the bottom).
    pub fn update_zip(&self, zip_path: String, id: String) -> Result<DictInfo, DictError> {
        self.install(Path::new(&zip_path), Some(&id))
    }

    /// Takes ownership of an open Unix file descriptor (e.g. from Android
    /// `ParcelFileDescriptor.detachFd()`). A regular, mappable file is read in
    /// place via `mmap` directly on the open descriptor (never re-opening
    /// `/proc/self/fd`, which Android scoped storage / SELinux rejects with
    /// `EACCES`); anything else (pipes, cloud streams, or descriptors that
    /// reject `mmap`) is copied to a temporary file first.
    pub fn import_zip_fd(&self, fd: i32) -> Result<DictInfo, DictError> {
        #[cfg(unix)]
        {
            use std::io::{Seek, SeekFrom};
            use std::os::fd::FromRawFd;
            if fd < 0 {
                return Err(DictError::msg(
                    "Invalid file descriptor for dictionary ZIP.",
                ));
            }
            // Safety: caller transferred exclusive ownership via ParcelFileDescriptor.detachFd().
            let mut file = unsafe { File::from_raw_fd(fd) };
            let regular =
                file.metadata().is_ok_and(|m| m.is_file()) && file.seek(SeekFrom::Start(0)).is_ok();
            if regular {
                // Safety: the zip is only read; mmap operates on the open
                // descriptor directly without re-opening its path via /proc/self/fd.
                if let Ok(map) = unsafe { memmap2::Mmap::map(&file) } {
                    let r = self.install_bytes(&map[..], "dictionary.zip", None);
                    drop(map);
                    drop(file);
                    return r;
                }
                let _ = file.seek(SeekFrom::Start(0));
            }
            let tmp = self.root.join(format!(".import-{}.zip", format::new_id()));
            let copied = File::create(&tmp)
                .and_then(|mut out| std::io::copy(&mut file, &mut out).map(|_| ()))
                .map_err(|e| DictError::msg(e.to_string()));
            drop(file);
            let r = copied.and_then(|_| self.install(&tmp, None));
            let _ = std::fs::remove_file(&tmp);
            r
        }
        #[cfg(not(unix))]
        {
            let _ = fd;
            Err(DictError::msg(
                "File-descriptor import is only supported on Unix/Android.",
            ))
        }
    }

    /// Look up `text` as the reader does on the desktop: in the language its
    /// script and the open book give it, with (for Chinese) the listed words
    /// written apart from its first character (说了梦话 → 说梦话) first, and
    /// the word of a doubled or A-not-A form (高高兴兴 → 高兴) after any
    /// entry for the whole form.
    pub fn lookup_in_book(
        &self,
        text: String,
        matcher: Option<Arc<crate::vocab::VocabMatcher>>,
    ) -> Vec<DictLookupGroup> {
        // One call from Kotlin: the cut (microseconds, and only when a split
        // or doubled word could start here) happens on this side.
        let ends = matcher
            .map(|m| m.word_ends(clean_query(&text).to_owned()))
            .unwrap_or_default();
        self.lookup_in_text(text, ends)
    }

    /// [`Self::lookup_in_book`] with the word ends given (in characters
    /// from `text`'s start).
    pub fn lookup_in_text(&self, text: String, ends: Vec<u32>) -> Vec<DictLookupGroup> {
        let text = clean_query(&text);
        if text.is_empty() {
            return Vec::new();
        }
        let mut l = self.loaded.lock().unwrap();
        let lang = l.engine.lang_of(text);
        let hint = lang
            .is_ja()
            .then(|| crate::japanese::hint_at_start(text))
            .flatten();
        let mut found = match &hint {
            Some(hint) => l
                .engine
                .lookup_ja_hinted(text, hint, MAX_LOOKUP_GROUPS, true),
            None => l.engine.lookup_limit(text, MAX_LOOKUP_GROUPS, true),
        };
        if !ends.is_empty() && lang == Lang::Zh {
            let ends: Vec<usize> = ends.into_iter().map(|e| e as usize).collect();
            found = l.engine.with_split(found, text, &ends);
        }
        convert(&l, &found, text, lang, hint.as_ref())
    }

    /// Context-aware lookup at UTF-16 `utf16_offset` inside full `paragraph`:
    /// - European languages: POS-hinted separable verbs, compounds, MWEs.
    /// - Japanese: full-paragraph Sudachi `hint_at(paragraph, byte_off)` so readings
    ///   and boundaries benefit from preceding context (matching desktop).
    /// - Korean: contextual Kiwi lemma from `matcher.korean_word_around`, falling
    ///   back to prefix lookup on the slice.
    pub fn lookup_in_paragraph_context(
        &self,
        paragraph: String,
        utf16_offset: u32,
        lang_code: String,
        matcher: Option<Arc<crate::vocab::VocabMatcher>>,
    ) -> Vec<DictLookupGroup> {
        let Some(lang) = Lang::from_code(&lang_code) else {
            return Vec::new();
        };
        if lang.is_latin() {
            return self.lookup_latin_in_context(paragraph, utf16_offset, lang_code);
        }
        let byte_off = utf16_to_byte(&paragraph, utf16_offset as usize);
        let slice = paragraph.get(byte_off..).unwrap_or("");
        let clean = clean_query(slice);
        if clean.is_empty() {
            return Vec::new();
        }
        if lang == Lang::Ja {
            let mut l = self.loaded.lock().unwrap();
            let hint = crate::japanese::hint_at(&paragraph, byte_off);
            let found = match &hint {
                Some(hint) => l
                    .engine
                    .lookup_ja_hinted(clean, hint, MAX_LOOKUP_GROUPS, true),
                None => l.engine.lookup_limit(clean, MAX_LOOKUP_GROUPS, true),
            };
            return convert(&l, &found, clean, lang, hint.as_ref());
        }
        if lang == Lang::Ko
            && let Some(bw) = matcher
                .as_ref()
                .and_then(|m| m.korean_word_around(paragraph.clone(), utf16_offset))
                .filter(|bw| bw.start == utf16_offset)
        {
            // Only apply Kiwi's lemma when the tap starts at the morpheme's
            // start (matching desktop's `segmented_word_at`). Tapping inside a
            // morpheme or on a particle falls through to exact-offset lookup.
            let len = paragraph[byte_off..utf16_to_byte(&paragraph, bw.end as usize)]
                .chars()
                .count();
            let mut l = self.loaded.lock().unwrap();
            let (found, _) =
                l.engine
                    .lookup_korean_lemma(clean, &bw.word, len, true, MAX_LOOKUP_GROUPS, true);
            return convert(&l, &found, clean, lang, None);
        }
        self.lookup_in_book(slice.to_owned(), matcher)
    }

    pub fn lookup(&self, text: String) -> Vec<DictLookupGroup> {
        self.lookup_in_text(text, Vec::new())
    }

    /// Context-aware English/German/French lookup at a tapped UTF-16 offset in `paragraph`:
    /// resolves German separable verbs (`ruft … an`), German compounds, French elisions &
    /// enclitics, and English phrasal verbs, returning UTF-16 extra highlight spans & gender.
    pub fn lookup_latin_in_context(
        &self,
        paragraph: String,
        utf16_offset: u32,
        lang_code: String,
    ) -> Vec<DictLookupGroup> {
        let Some(lang) = Lang::from_code(&lang_code).filter(|l| l.is_latin()) else {
            return Vec::new();
        };
        let byte_off = utf16_to_byte(&paragraph, utf16_offset as usize);
        let pos_hint = hanstat_analysis::european::pos_hint_at_byte(lang, &paragraph, byte_off);
        let mut l = self.loaded.lock().unwrap();
        let found = l.engine.lookup_latin_in_context_hinted(
            lang,
            &paragraph,
            byte_off,
            pos_hint,
            MAX_LOOKUP_GROUPS,
            true,
        );
        convert_with_paragraph(&l, &found, &found.text, lang, None, Some(&paragraph))
    }

    /// Context-aware lookup for words tapped inside a dictionary popup (supports CJK, Korean,
    /// and European languages with bilingual gloss language inference and installed-language fallback).
    pub fn lookup_in_popup(
        &self,
        text: String,
        utf16_offset: u32,
        primary_lang_code: String,
        source_dict_id: Option<String>,
        is_explicit_link: bool,
        is_example_line: bool,
    ) -> DictPopupLookupResult {
        let primary_lang = Lang::from_code(&primary_lang_code).unwrap_or(Lang::Zh);
        if text.is_empty() {
            return DictPopupLookupResult {
                groups: Vec::new(),
                resolved_lang: primary_lang.tag().to_owned(),
            };
        }
        let byte_off = utf16_to_byte(&text, utf16_offset as usize);
        let mut l = self.loaded.lock().unwrap();
        let ctx = hanstat_dict::lookup::PopupLookupCtx {
            primary_lang,
            source_dict_idx: None,
            source_dict_id: source_dict_id.as_deref(),
            is_explicit_link,
            is_example_line,
        };
        let (found, resolved_lang) = l.engine.lookup_in_popup_context(
            &text,
            byte_off,
            ctx,
            hanstat_analysis::european::pos_hint_at_byte,
            crate::japanese::hint_at_start,
            MAX_LOOKUP_GROUPS,
            true,
        );
        let slice = if resolved_lang.is_latin() {
            found.text.as_str()
        } else {
            text.get(byte_off..).unwrap_or(&found.text)
        };
        let hint = resolved_lang
            .is_ja()
            .then(|| crate::japanese::hint_at_start(slice))
            .flatten();
        let groups =
            convert_with_paragraph(&l, &found, slice, resolved_lang, hint.as_ref(), Some(&text));
        DictPopupLookupResult {
            groups,
            resolved_lang: resolved_lang.tag().to_owned(),
        }
    }

    /// The styled lines of a sense the lookup left `deferred`.
    pub fn gloss_lines(&self, gloss: GlossRef) -> Vec<crate::gloss::GlossLine> {
        let mut l = self.loaded.lock().unwrap();
        let Some(pos) = l.position(&gloss.dictionary_id) else {
            return Vec::new();
        };
        let Some(json) = gloss.json(&mut l.engine, pos) else {
            return Vec::new();
        };
        let (mut lines, plain) =
            crate::gloss::gloss_lines_with_plain(json.as_bytes(), Some(&l.sheets[pos]));
        if lines.is_empty() {
            lines = crate::gloss::plain_lines(&plain);
        }
        // As in the lookup: the forms are shown under the headword.
        crate::gloss::take_forms(&mut lines);
        lines
    }

    /// On-demand Anki-safe structured-content HTML for one sense (computed only
    /// when adding a card instead of eagerly on every popup lookup).
    pub fn anki_html(&self, gloss: GlossRef) -> String {
        let mut l = self.loaded.lock().unwrap();
        let Some(pos) = l.position(&gloss.dictionary_id) else {
            return String::new();
        };
        let Some(json) = gloss.json(&mut l.engine, pos) else {
            return String::new();
        };
        let sheet = l.sheets.get(pos).map(|s| s.as_ref());
        hanstat_dict::sc::glossary_for_anki_with_sheet(&json, sheet).unwrap_or_default()
    }

    /// On-demand card-ready HTML and clean plain-text definition lines for one
    /// sense (strips headword echoes, CSS `display: none` nodes, folds, and
    /// footers, while keeping external `http(s)://` links clickable in HTML).
    pub fn anki_card_gloss(&self, gloss: GlossRef) -> AnkiSenseGloss {
        let mut l = self.loaded.lock().unwrap();
        let Some(pos) = l.position(&gloss.dictionary_id) else {
            return AnkiSenseGloss::default();
        };
        let Some(json) = gloss.json(&mut l.engine, pos) else {
            return AnkiSenseGloss::default();
        };
        let sheet = l.sheets.get(pos).map(|s| s.as_ref());
        let html = hanstat_dict::sc::glossary_for_anki_with_sheet(&json, sheet).unwrap_or_default();
        let plain_lines = hanstat_dict::gloss::card_plain_lines(json.as_bytes(), sheet);
        AnkiSenseGloss { html, plain_lines }
    }

    /// On-demand Korean conjugation & grammar breakdown combining curated
    /// offline explanations with live KRDICT/STDICT ending excerpts from the
    /// user's enabled Korean dictionaries.
    pub fn explain_korean_grammar(
        &self,
        surface: String,
        headword: String,
        trace: Vec<String>,
    ) -> KoGrammarExplanation {
        let refs: Vec<&str> = trace.iter().map(String::as_str).collect();
        let base = hanstat_reading_core::ko_grammar::explain(&surface, &headword, &refs);
        let mut l = self.loaded.lock().unwrap();
        let mut notes = Vec::with_capacity(base.notes.len());
        for n in base.notes {
            let mut dict_glosses = Vec::new();
            if !n.dict_queries.is_empty() {
                let res = l.engine.lookup_korean_ending(&n.dict_queries, 2, false);
                for g in res.groups.iter().take(2) {
                    for part in g.parts.iter().take(2) {
                        let dict_title = l
                            .engine
                            .dicts
                            .get(part.dict)
                            .map(|d| d.title.clone())
                            .unwrap_or_default();
                        let raw_refs: Vec<&str> = part
                            .glossaries
                            .iter()
                            .filter_map(|gl| gl.json.as_deref().ok())
                            .collect();
                        let summary =
                            hanstat_dict::gloss::ending_gloss_summary(&raw_refs, &g.headword);
                        if !summary.is_empty() {
                            dict_glosses.push(KoGrammarDictGloss {
                                dict_title,
                                headword: g.headword.clone(),
                                summary,
                                query: g.headword.clone(),
                            });
                            if dict_glosses.len() >= 2 {
                                break;
                            }
                        }
                    }
                    if dict_glosses.len() >= 2 {
                        break;
                    }
                }
            }
            notes.push(KoGrammarNote {
                label: n.label,
                category: n.category,
                short_gloss: n.short_gloss,
                explanation: n.explanation,
                nikl_level: n.nikl_level,
                dict_glosses,
            });
        }
        KoGrammarExplanation {
            surface: base.surface,
            headword: base.headword,
            steps: base
                .steps
                .into_iter()
                .map(|s| KoConjugationStep {
                    from: s.from,
                    to: s.to,
                    label: s.label,
                    mechanical: s.mechanical,
                })
                .collect(),
            notes,
        }
    }
}

impl DictionaryEngine {
    pub(crate) fn with_engine<T>(&self, f: impl FnOnce(&Engine) -> T) -> T {
        f(&self.loaded.lock().unwrap().engine)
    }

    pub(crate) fn with_engine_and_sheets_mut<T>(
        &self,
        f: impl FnOnce(&mut Engine, &[std::sync::Arc<hanstat_dict::gloss::Sheet>]) -> T,
    ) -> T {
        let mut guard = self.loaded.lock().unwrap();
        let Loaded { engine, sheets, .. } = &mut *guard;
        f(engine, sheets)
    }

    pub(crate) fn reload(&self) {
        let (lang, freq_sort) = {
            let l = self.loaded.lock().unwrap();
            (l.book_lang, l.freq_sort.clone())
        };
        let rebuilt = Loaded::load(&self.root, lang, freq_sort);
        let mut l = self.loaded.lock().unwrap();
        *l = rebuilt;
    }

    fn install(&self, zip: &Path, replace: Option<&str>) -> Result<DictInfo, DictError> {
        let (id, _) = manage::install(
            &self.root,
            zip,
            replace,
            &import::Progress::default(),
            &AtomicBool::new(false),
            |id| {
                // Unmap the revision being replaced before its folder moves.
                self.loaded.lock().unwrap().engine.unload(&[id.to_owned()]);
                Ok(())
            },
        )?;
        self.finish_install(&id)
    }

    #[cfg(any(unix, test))]
    fn install_bytes(
        &self,
        zip_bytes: &[u8],
        label: &str,
        replace: Option<&str>,
    ) -> Result<DictInfo, DictError> {
        let (id, _) = manage::install_bytes(
            &self.root,
            zip_bytes,
            label,
            replace,
            &import::Progress::default(),
            &AtomicBool::new(false),
            |id| {
                self.loaded.lock().unwrap().engine.unload(&[id.to_owned()]);
                Ok(())
            },
        )?;
        self.finish_install(&id)
    }

    fn finish_install(&self, id: &str) -> Result<DictInfo, DictError> {
        self.reload();
        self.list()
            .into_iter()
            .find(|d| d.id == id)
            .ok_or_else(|| DictError::msg("The dictionary was imported but can't be opened."))
    }
}

fn info(e: &format::Entry, m: &format::Meta, position: usize, resolved_lang: Lang) -> DictInfo {
    let freq_count = if m.has_freq() { m.freqs } else { 0 };
    let ipa_count = if m.has_pron() { m.freqs } else { 0 };
    let pitch_count = if m.has_pitch() { m.freqs } else { 0 };
    let (index_url, download_url) = m
        .update
        .as_ref()
        .map(|u| (u.index_url.clone(), u.download_url.clone()))
        .unwrap_or_default();
    let count = |n: u64| n.min(u32::MAX as u64) as u32;
    DictInfo {
        id: e.id.clone(),
        title: m.title.clone(),
        revision: m.revision.clone(),
        author: m.author.clone().unwrap_or_default(),
        source_language: m.source_language.clone().unwrap_or_default(),
        effective_language: resolved_lang.spec().name.to_owned(),
        language_override: e.lang.map(|l| l.tag().to_owned()).unwrap_or_default(),
        kind_label: m.kind_label().to_owned(),
        index_url,
        download_url,
        enabled: e.enabled,
        collapsed: e.collapsed,
        position: position as u32,
        term_count: count(m.terms),
        freq_count: count(freq_count),
        ipa_count: count(ipa_count),
        pitch_count: count(pitch_count),
        kanji_count: count(m.kanji),
        max_len: m.max_len,
        bytes: m.bytes,
    }
}

/// The text from its first letter: the reader may hand over leading spaces
/// or marks.
fn clean_query(raw: &str) -> &str {
    raw.trim_start_matches(|c: char| {
        c.is_whitespace() || matches!(c, '\u{200b}' | '\u{feff}' | '\u{3000}')
    })
}

/// The engine's groups as the popup takes them: plain and styled lines,
/// the first [`EAGER_STYLED_SENSES`] senses styled now and the rest when
/// they scroll into view.
fn utf16_to_byte(text: &str, target_u16: usize) -> usize {
    let mut u16_pos = 0usize;
    for (b, ch) in text.char_indices() {
        if u16_pos >= target_u16 {
            return b;
        }
        u16_pos += ch.len_utf16();
    }
    text.len()
}

fn byte_to_utf16(text: &str, byte_idx: usize) -> u32 {
    let clamped = byte_idx.min(text.len());
    text[..clamped].encode_utf16().count() as u32
}

/// `found`, the entries for `text` in `lang`; `hint`: the analysis of the
/// Japanese word there.
fn convert(
    l: &Loaded,
    found: &Lookup,
    text: &str,
    lang: Lang,
    hint: Option<&JaHint>,
) -> Vec<DictLookupGroup> {
    convert_with_paragraph(l, found, text, lang, hint, None)
}

fn convert_with_paragraph(
    l: &Loaded,
    found: &Lookup,
    text: &str,
    lang: Lang,
    hint: Option<&JaHint>,
    paragraph: Option<&str>,
) -> Vec<DictLookupGroup> {
    let mut styled = 0usize;
    let mut out = Vec::with_capacity(found.groups.len());
    let ja = lang.is_ja().then(crate::japanese::analyzer).flatten();
    for g in &found.groups {
        // Only the Korean word at the pointer gets an entry without a
        // dictionary here; the reader makes the other languages'.
        if g.is_unlisted() && !lang.is_ko() {
            continue;
        }
        let mut forms: Vec<String> = Vec::new();
        let mut form_scan = true;
        let mut senses = Vec::new();
        for part in &g.parts {
            let dict = &l.engine.dicts[part.dict];
            let sheet = &l.sheets[part.dict];
            for gl in &part.glossaries {
                let Ok(json) = &gl.json else {
                    continue;
                };
                let tags = match (gl.def_tags.trim(), gl.term_tags.trim()) {
                    ("", t) | (t, "") => t.to_owned(),
                    (a, b) => format!("{a} {b}"),
                };
                let gloss_ref = || GlossRef {
                    dictionary_id: dict.id.clone(),
                    block: gl.slot,
                    offset: 0,
                    len: 0,
                    base: gl.base.clone(),
                };
                if styled >= EAGER_STYLED_SENSES {
                    if json.len() <= 2 || hanstat_dict::lookup::is_deinflection_only_glossary(json)
                    {
                        continue;
                    }
                    // One glossary walk per group at most for forms the
                    // lookup does not style.
                    if forms.is_empty() && form_scan {
                        form_scan = false;
                        if crate::gloss::may_have_form_pills(json.as_bytes()) {
                            forms.extend(crate::gloss::take_forms(&mut crate::gloss::gloss_lines(
                                json.as_bytes(),
                                Some(sheet),
                            )));
                        }
                    }
                    let gref = gloss_ref();
                    styled += 1;
                    senses.push(DictSense {
                        dictionary_id: dict.id.clone(),
                        dictionary_title: dict.title.clone(),
                        reading: g.reading.clone(),
                        tags,
                        glosses: Vec::new(),
                        anki_html: String::new(),
                        lines: Vec::new(),
                        score: gl.score,
                        deferred: Some(gref.clone()),
                        gloss_ref: Some(gref),
                    });
                    continue;
                }
                let (mut all, fallback_plain) =
                    crate::gloss::gloss_lines_with_plain(json.as_bytes(), Some(sheet));
                forms.extend(crate::gloss::take_forms(&mut all));
                let mut glosses = hanstat_dict::gloss::plain_lines_from_gloss(&all);
                if glosses.is_empty() {
                    glosses = fallback_plain;
                    if let Some(found) =
                        glosses.first().and_then(|t| crate::gloss::bracket_forms(t))
                    {
                        glosses.remove(0);
                        forms.extend(found);
                    }
                }
                let (mut lines, whole) = crate::gloss::shown_lines(all);
                if glosses.is_empty() && lines.is_empty() {
                    continue;
                }
                let gref = gloss_ref();
                styled += 1;
                if lines.is_empty() && whole {
                    lines = crate::gloss::plain_lines(&glosses);
                }
                senses.push(DictSense {
                    dictionary_id: dict.id.clone(),
                    dictionary_title: dict.title.clone(),
                    reading: g.reading.clone(),
                    tags,
                    glosses,
                    anki_html: String::new(),
                    lines,
                    score: gl.score,
                    deferred: (!whole).then(|| gref.clone()),
                    gloss_ref: Some(gref),
                });
            }
        }
        if senses.is_empty() && !g.is_unlisted() {
            continue;
        }
        forms.extend(g.forms.iter().cloned());
        let mut seen = HashSet::new();
        let forms = forms
            .into_iter()
            .filter(|f| *f != g.headword && seen.insert(f.clone()))
            .collect();
        let has_kanji_dicts = l.engine.dicts.iter().any(|d| d.kanji);
        let kanji = if has_kanji_dicts {
            let mut seen_chars = HashSet::new();
            let mut k_out = Vec::new();
            for ch in g.headword.chars() {
                if !hanstat_reading_core::chars::is_han(ch) || !seen_chars.insert(ch) {
                    continue;
                }
                for (dict_idx, entry) in l.engine.kanji(ch) {
                    let dict_title = l
                        .engine
                        .dicts
                        .get(dict_idx)
                        .map(|d| d.title.clone())
                        .unwrap_or_default();
                    let stats = entry
                        .stats
                        .into_iter()
                        .filter(|(k, v)| !k.trim().is_empty() && !v.trim().is_empty())
                        .map(|(k, v)| format!("{k}: {v}"))
                        .collect();
                    k_out.push(DictKanjiEntry {
                        character: ch.to_string(),
                        dictionary_title: dict_title,
                        onyomi: entry.onyomi,
                        kunyomi: entry.kunyomi,
                        tags: entry.tags,
                        meanings: entry.meanings,
                        stats,
                    });
                }
            }
            k_out
        } else {
            Vec::new()
        };
        let gender = match g.gender {
            Some(hanstat_dict::lookup::GrammaticalGender::Masculine) => "m".to_owned(),
            Some(hanstat_dict::lookup::GrammaticalGender::Feminine) => "f".to_owned(),
            Some(hanstat_dict::lookup::GrammaticalGender::Neuter) => "n".to_owned(),
            Some(hanstat_dict::lookup::GrammaticalGender::MasculineFeminine) => "mf".to_owned(),
            None => String::new(),
        };
        let extra_spans_utf16 = if let Some(para) = paragraph {
            let mut spans = Vec::with_capacity(g.extra_spans.len() * 2);
            for r in &g.extra_spans {
                spans.push(byte_to_utf16(para, r.start));
                spans.push(byte_to_utf16(para, r.end));
            }
            spans
        } else {
            Vec::new()
        };
        let marked = g.marked_as(text, lang, hint, |w| {
            hanstat_analysis::japanese::word_key(ja.as_ref()?, w)
        });
        out.push(DictLookupGroup {
            term: g.headword.clone(),
            vocab_word: marked.word,
            form: marked.form,
            written: marked.written,
            unlisted: g.is_unlisted(),
            trace: trace_of(g, &found.text),
            matched_length: g.matched as u32,
            readings: if g.reading.is_empty() {
                Vec::new()
            } else {
                vec![g.reading.clone()]
            },
            pronunciations: g.pron.clone(),
            pitch: g.pitch.clone(),
            freqs: freqs_of(l, g),
            senses,
            forms,
            kanji,
            gender,
            extra_spans_utf16,
        });
    }
    out
}

/// How the group was reached: the endings taken off, or how a Chinese word
/// written apart or doubled was found.
fn trace_of(g: &Group, text: &str) -> Vec<String> {
    let mut out = g.trace_labels(text);
    if let Some(note) = &g.trace_note
        && !note.is_empty()
        && !out.contains(note)
    {
        out.insert(0, note.clone());
    }
    out
}

/// Frequency badges, lowest (commonest) first, each dictionary's display once.
fn freqs_of(l: &Loaded, g: &Group) -> Vec<DictFreqBadge> {
    let mut freqs: Vec<DictFreqBadge> = g
        .freqs
        .iter()
        .flat_map(|b| {
            let title = &l.engine.dicts[b.dict].title;
            b.values.iter().map(move |v| DictFreqBadge {
                dictionary_title: title.clone(),
                display: v.display.clone(),
                value: v.value,
            })
        })
        .collect();
    freqs.sort_by_key(|f| f.value);
    let mut seen = HashSet::new();
    freqs.retain(|f| seen.insert((f.dictionary_title.clone(), f.display.clone())));
    let is_ja_group = g
        .parts
        .iter()
        .any(|p| l.engine.dicts.get(p.dict).is_some_and(|d| d.lang.is_ja()));
    if is_ja_group
        && freqs.is_empty()
        && !l.engine.has_freq_for(Lang::Ja)
        && let Some(rank) = hanstat_analysis::japanese::jiten_rank_for_headword(&g.headword)
    {
        freqs.push(DictFreqBadge {
            dictionary_title: "Jiten Novel".to_owned(),
            display: format!("#{rank}"),
            value: rank as i32,
        });
    }
    freqs
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::fs::File;
    use std::io::Write;

    /// Words written apart (说了梦话) and doubled (高高兴兴) are found from
    /// their first character, given where the book's words end.
    #[test]
    fn chinese_lookup_in_text_finds_split_and_doubled_words() {
        use zip::write::SimpleFileOptions;
        let root = std::env::temp_dir().join(format!("hanstat-zh-split-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let zip_path = root.join("zh.zip");
        {
            let mut zip = zip::ZipWriter::new(File::create(&zip_path).unwrap());
            let opts = SimpleFileOptions::default();
            zip.start_file("index.json", opts).unwrap();
            zip.write_all(
                br#"{"title":"Zh test","revision":"1","format":3,"sourceLanguage":"zh"}"#,
            )
            .unwrap();
            zip.start_file("term_bank_1.json", opts).unwrap();
            zip.write_all(
                r#"[["说","shuō","","",1,["to speak"],1,""],
                    ["说梦话","shuō mènghuà","","",1,["to talk in one's sleep"],2,""],
                    ["高兴","gāoxìng","","",1,["happy"],3,""],
                    ["高","gāo","","",1,["tall"],4,""]]"#
                    .as_bytes(),
            )
            .unwrap();
            zip.finish().unwrap();
        }
        let engine =
            DictionaryEngine::open(root.join("dicts").to_string_lossy().into_owned()).unwrap();
        engine
            .import_zip(zip_path.to_string_lossy().into_owned())
            .unwrap();
        // 说 | 了 | 梦话 | 。
        let res = engine.lookup_in_text("说了梦话。".to_string(), vec![1, 2, 4, 5]);
        assert_eq!(res[0].term, "说梦话");
        assert_eq!(res[0].vocab_word, "说梦话");
        assert_eq!(res[0].matched_length, 4);
        assert_eq!(res[1].term, "说");
        // 高高兴兴 | 地
        let res = engine.lookup_in_text("高高兴兴地".to_string(), vec![4, 5]);
        let terms: Vec<&str> = res.iter().map(|g| g.term.as_str()).collect();
        assert_eq!(terms, ["高兴", "高"]);
        assert_eq!(res[0].matched_length, 4);
        drop(engine);
        let _ = fs::remove_dir_all(&root);
    }

    /// Past the first screen, senses are styled when they scroll into view.
    #[test]
    fn senses_past_the_first_screen_are_styled_on_demand() {
        use zip::write::SimpleFileOptions;
        let root = std::env::temp_dir().join(format!("hanstat-zh-deferred-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let zip_path = root.join("zh.zip");
        {
            let mut zip = zip::ZipWriter::new(File::create(&zip_path).unwrap());
            let opts = SimpleFileOptions::default();
            zip.start_file("index.json", opts).unwrap();
            zip.write_all(
                br#"{"title":"Zh test","revision":"1","format":3,"sourceLanguage":"zh"}"#,
            )
            .unwrap();
            zip.start_file("term_bank_1.json", opts).unwrap();
            let bank: Vec<String> = (0..7)
                .map(|i| {
                    format!(
                        r#"["过","guò","","",0,[{{"type":"structured-content","content":{{"tag":"span","style":{{"fontWeight":"bold"}},"content":"sense {i}"}}}}],{i},""]"#
                    )
                })
                .collect();
            zip.write_all(format!("[{}]", bank.join(",")).as_bytes())
                .unwrap();
            zip.finish().unwrap();
        }
        let engine =
            DictionaryEngine::open(root.join("dicts").to_string_lossy().into_owned()).unwrap();
        engine
            .import_zip(zip_path.to_string_lossy().into_owned())
            .unwrap();
        let res = engine.lookup("过".to_string());
        let senses: Vec<&DictSense> = res.iter().flat_map(|g| &g.senses).collect();
        assert_eq!(senses.len(), 7);
        for (i, sense) in senses.iter().enumerate() {
            let lines = if i < EAGER_STYLED_SENSES {
                assert!(sense.deferred.is_none(), "sense {i} styled up front");
                sense.lines.clone()
            } else {
                assert!(sense.lines.is_empty(), "sense {i} waits");
                engine.gloss_lines(sense.deferred.clone().unwrap())
            };
            assert_eq!(lines.len(), 1, "sense {i}");
            assert!(lines[0].spans[0].bold, "sense {i} keeps its look");
            assert_eq!(lines[0].spans[0].text, format!("sense {i}"));
            if i < EAGER_STYLED_SENSES {
                assert_eq!(lines[0].spans[0].text, sense.glosses[0]);
            } else {
                assert!(
                    sense.glosses.is_empty(),
                    "deferred sense {i} skips eager plain parse"
                );
            }
        }
        let mut gone = senses[EAGER_STYLED_SENSES].deferred.clone().unwrap();
        gone.dictionary_id = "missing".into();
        assert!(engine.gloss_lines(gone).is_empty());
        drop(engine);
        let _ = fs::remove_dir_all(&root);
    }

    /// Each pronunciation is its own group, as on the desktop (CC-CEDICT's 过
    /// is Guō, guò and guo); readings differing only in spacing are one.
    #[test]
    fn chinese_lookup_groups_by_reading() {
        use zip::write::SimpleFileOptions;
        let root = std::env::temp_dir().join(format!("hanstat-zh-readings-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let zip_path = root.join("zh.zip");
        {
            let mut zip = zip::ZipWriter::new(File::create(&zip_path).unwrap());
            let opts = SimpleFileOptions::default();
            zip.start_file("index.json", opts).unwrap();
            zip.write_all(
                br#"{"title":"Zh test","revision":"1","format":3,"sourceLanguage":"zh"}"#,
            )
            .unwrap();
            zip.start_file("term_bank_1.json", opts).unwrap();
            zip.write_all(
                r#"[["过","Guō","","",0,["surname Guo"],1,""],
                    ["过","guō","","",0,["a lowercase twin"],1,""],
                    ["过","guò","","",0,["to cross"],2,""],
                    ["过","guo","","",0,["(experienced action marker)"],3,""],
                    ["画蛇添足","huàshé tiānzú","","",0,["to ruin by adding"],4,""],
                    ["画蛇添足","huàshétiānzú","","",0,["to overdo it"],5,""]]"#
                    .as_bytes(),
            )
            .unwrap();
            zip.finish().unwrap();
        }
        let engine =
            DictionaryEngine::open(root.join("dicts").to_string_lossy().into_owned()).unwrap();
        engine
            .import_zip(zip_path.to_string_lossy().into_owned())
            .unwrap();
        let res = engine.lookup("过".to_string());
        let readings: Vec<&[String]> = res.iter().map(|g| g.readings.as_slice()).collect();
        assert_eq!(
            readings,
            [["guō"], ["guò"], ["guo"]],
            "Guō and guō show once, lowercase"
        );
        assert_eq!(
            res.iter().map(|g| g.senses.len()).collect::<Vec<_>>(),
            [2, 1, 1]
        );
        assert!(res.iter().all(|g| g.term == "过"));
        let res = engine.lookup("画蛇添足".to_string());
        assert_eq!(res.len(), 1);
        assert_eq!(res[0].senses.len(), 2);
        drop(engine);
        let _ = fs::remove_dir_all(&root);
    }

    /// A Korean Yomitan dictionary imported as the app imports one: the
    /// lookup deinflects, checks rule identifiers and reports the trace.
    #[test]
    fn korean_lookup_deinflects_with_rules() {
        use zip::write::SimpleFileOptions;
        let root = std::env::temp_dir().join(format!("hanstat-ko-dict-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let zip_path = root.join("ko.zip");
        {
            let mut zip = zip::ZipWriter::new(File::create(&zip_path).unwrap());
            let opts = SimpleFileOptions::default();
            zip.start_file("index.json", opts).unwrap();
            zip.write_all(
                br#"{"title":"Ko test","revision":"1","format":3,"sourceLanguage":"ko"}"#,
            )
            .unwrap();
            zip.start_file("term_bank_1.json", opts).unwrap();
            zip.write_all(
                r#"[["먹다","먹다","","v",10,["to eat"],1,""],
                    ["먹다","먹다","","n",5,["(noun reading)"],2,""],
                    ["춥다","춥다","","adj",8,["to be cold"],3,""],
                    ["밥","밥","","n",9,["rice"],4,""]]"#
                    .as_bytes(),
            )
            .unwrap();
            zip.finish().unwrap();
        }
        let engine =
            DictionaryEngine::open(root.join("dicts").to_string_lossy().into_owned()).unwrap();
        engine
            .import_zip(zip_path.to_string_lossy().into_owned())
            .unwrap();

        let res = engine.lookup("먹었어요.".to_string());
        assert_eq!(res[0].term, "먹다");
        assert_eq!(res[0].matched_length, 4);
        assert!(!res[0].trace.is_empty());
        // Marked known as the word, or as the form where each counts apart.
        assert_eq!(res[0].vocab_word, "먹다");
        assert_eq!(res[0].form, "먹었어요");
        assert_eq!(res[0].written, "먹었어요");
        assert!(!res[0].unlisted);
        let glosses: Vec<&str> = res[0]
            .senses
            .iter()
            .flat_map(|s| s.glosses.iter().map(String::as_str))
            .collect();
        assert_eq!(glosses, ["to eat"], "the noun 먹다 is not a verb form");

        let res = engine.lookup("추워요".to_string());
        assert_eq!(res[0].term, "춥다");
        // The word as written matches anything; no Chinese path for Hangul.
        let res = engine.lookup("밥을 먹고".to_string());
        assert_eq!(res[0].term, "밥");
        assert!(res[0].trace.is_empty());
        drop(engine);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn ipa_pronunciation_dict_populates_group_pronunciations_separately_from_freqs() {
        let dir = std::env::temp_dir().join(format!("yedu-ipa-dict-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let term_zip = dir.join("krdict.zip");
        {
            let mut z = zip::ZipWriter::new(File::create(&term_zip).unwrap());
            let opts = zip::write::SimpleFileOptions::default();
            z.start_file("index.json", opts).unwrap();
            z.write_all(
                br#"{"title":"Mini KRDICT","revision":"1","format":3,"sourceLanguage":"ko"}"#,
            )
            .unwrap();
            z.start_file("term_bank_1.json", opts).unwrap();
            z.write_all(r#"[["국물","","n","",100,["broth; soup"],1,""]]"#.as_bytes())
                .unwrap();
            z.finish().unwrap();
        }
        let ipa_zip = dir.join("ko-ipa.zip");
        {
            let mut z = zip::ZipWriter::new(File::create(&ipa_zip).unwrap());
            let opts = zip::write::SimpleFileOptions::default();
            z.start_file("index.json", opts).unwrap();
            z.write_all(br#"{"title":"Korean Pronunciation","revision":"2","format":3,"sourceLanguage":"ko"}"#)
                .unwrap();
            z.start_file("term_meta_bank_1.json", opts).unwrap();
            z.write_all(
                r#"[["국물","ipa",{"reading":"국물","transcriptions":[{"ipa":"kuŋmuɭ"}]}]]"#
                    .as_bytes(),
            )
            .unwrap();
            z.finish().unwrap();
        }

        let store = dir.join("store");
        let engine = DictionaryEngine::open(store.to_string_lossy().into_owned()).unwrap();
        engine
            .import_zip(term_zip.to_string_lossy().into_owned())
            .unwrap();
        let ipa_info = engine
            .import_zip(ipa_zip.to_string_lossy().into_owned())
            .unwrap();
        assert_eq!(ipa_info.ipa_count, 1);

        let groups = engine.lookup("국물".to_string());
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].pronunciations, vec!["kuŋmuɭ".to_string()]);
        assert!(groups[0].freqs.is_empty());

        drop(engine);
        let _ = fs::remove_dir_all(&dir);
    }

    /// An update renames CC-CEDICT (`[revision]` in its title): it keeps its
    /// id, place and off state, and synced titles of the old revision still
    /// put it in its place.
    #[test]
    fn update_keeps_place_and_sync_matches_renamed_title() {
        let dir = std::env::temp_dir().join(format!("yedu-dict-update-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let zip = |name: &str, title: &str, gloss: &str| {
            let path = dir.join(name);
            let mut z = zip::ZipWriter::new(File::create(&path).unwrap());
            let opts = zip::write::SimpleFileOptions::default();
            z.start_file("index.json", opts).unwrap();
            z.write_all(
                format!(r#"{{"title":"{title}","revision":"1","format":3,"sourceLanguage":"zh"}}"#)
                    .as_bytes(),
            )
            .unwrap();
            z.start_file("term_bank_1.json", opts).unwrap();
            z.write_all(format!(r#"[["说话","shuo1 hua4","","",0,["{gloss}"],1,""]]"#).as_bytes())
                .unwrap();
            z.finish().unwrap();
            path.to_string_lossy().into_owned()
        };
        let store = dir.join("store").to_string_lossy().into_owned();
        let engine = DictionaryEngine::open(store.clone()).unwrap();
        let cedict = engine
            .import_zip(zip("a.zip", "CC-CEDICT [2026-11-16]", "old"))
            .unwrap();
        engine.import_zip(zip("b.zip", "Moe", "moe")).unwrap();
        engine.import_zip(zip("c.zip", "Other", "other")).unwrap();
        engine.set_enabled(cedict.id.clone(), false).unwrap();

        let info = engine
            .update_zip(
                zip("a2.zip", "CC-CEDICT [2026-12-10]", "new"),
                cedict.id.clone(),
            )
            .unwrap();
        assert_eq!((info.id.as_str(), info.position), (cedict.id.as_str(), 0));
        assert!(!info.enabled);
        let titles = |l: Vec<DictInfo>| l.into_iter().map(|d| d.title).collect::<Vec<_>>();
        assert_eq!(
            titles(engine.list()),
            ["CC-CEDICT [2026-12-10]", "Moe", "Other"]
        );
        engine.set_enabled(cedict.id.clone(), true).unwrap();
        let g = engine.lookup("说话".to_string());
        assert!(format!("{g:?}").contains("new") && !format!("{g:?}").contains("\"old\""));

        // The other device still knows the old title.
        let l = engine
            .apply_synced_config(
                vec![
                    "Other".into(),
                    "CC-CEDICT [2026-11-16]".into(),
                    "Moe".into(),
                ],
                Some(vec!["Other".into(), "Moe".into()]),
            )
            .unwrap();
        assert_eq!(
            titles(l.clone()),
            ["Other", "CC-CEDICT [2026-12-10]", "Moe"]
        );
        assert!(!l[1].enabled);

        // Reopened, with a crash left-over folder.
        drop(engine);
        fs::create_dir_all(dir.join("store").join(".tmp-x")).unwrap();
        let engine = DictionaryEngine::open(store).unwrap();
        assert_eq!(
            titles(engine.list()),
            ["Other", "CC-CEDICT [2026-12-10]", "Moe"]
        );
        assert!(!dir.join("store").join(".tmp-x").exists());
        drop(engine);
        let _ = fs::remove_dir_all(&dir);
    }

    /// Stores written by the old Android engine (fixture made with it) move
    /// into the shared store on open: order, on/off state, styles, update
    /// links, frequencies, pronunciations and Korean rules kept.
    #[test]
    fn old_android_stores_move_on_open() {
        let fixture =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/legacy-dicts");
        let dir = std::env::temp_dir().join(format!("yedu-dict-legacy-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        copy_dir(&fixture, &dir);
        let engine = DictionaryEngine::open(dir.to_string_lossy().into_owned()).unwrap();
        let list = engine.list();
        let titles: Vec<(&str, bool)> =
            list.iter().map(|d| (d.title.as_str(), d.enabled)).collect();
        assert_eq!(
            titles,
            [
                ("Legacy Zh", true),
                ("Legacy Freq", true),
                ("Legacy Ko", false),
                ("Legacy IPA", true)
            ]
        );
        assert!(!dir.join("manifest.json").exists());
        assert_eq!(list[0].index_url, "https://example.org/index.json");
        assert_eq!(list[0].term_count, 4);
        assert_eq!(
            list[1].freq_count, 2,
            "both reading-bound and reading-less freqs migrate"
        );
        assert_eq!(list[3].ipa_count, 1);
        let g = engine.lookup("渡口".to_string());
        assert_eq!(g[0].term, "渡口");
        assert_eq!(g[0].readings, ["dùkǒu"]);
        assert_eq!(g[0].freqs[0].display, "5000");
        assert_eq!(g[0].senses[0].glosses, ["n. ferry crossing"]);
        let g = engine.lookup("说".to_string());
        assert_eq!(g[0].term, "说");
        assert_eq!(
            g[0].freqs[0].display, "12",
            "reading-less legacy freq preserved"
        );
        let g = engine.lookup("过".to_string());
        assert_eq!(g.len(), 2, "Guō and guò");
        let ko = list[2].id.clone();
        engine.set_enabled(ko, true).unwrap();
        let g = engine.lookup("먹었어요".to_string());
        assert_eq!(g[0].term, "먹다");
        let glosses: Vec<String> = g[0].senses.iter().flat_map(|s| s.glosses.clone()).collect();
        assert_eq!(glosses, ["to eat"], "the rules came along");
        let g = engine.lookup("국물".to_string());
        assert_eq!(g[0].pronunciations, ["kuŋmuɭ"]);
        // Reopened: nothing to move any more.
        drop(engine);
        let engine = DictionaryEngine::open(dir.to_string_lossy().into_owned()).unwrap();
        assert_eq!(engine.list().len(), 4);
        drop(engine);
        let _ = fs::remove_dir_all(&dir);
    }

    fn copy_dir(from: &std::path::Path, to: &std::path::Path) {
        fs::create_dir_all(to).unwrap();
        for e in fs::read_dir(from).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                copy_dir(&p, &to.join(e.file_name()));
            } else {
                fs::copy(&p, to.join(e.file_name())).unwrap();
            }
        }
    }

    /// Japanese: inflected forms, kana readings and the book's language.
    #[test]
    fn japanese_lookup_deinflects_and_matches_readings() {
        let dir = std::env::temp_dir().join(format!("yedu-dict-ja-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("ja.zip");
        {
            let mut z = zip::ZipWriter::new(File::create(&path).unwrap());
            let opts = zip::write::SimpleFileOptions::default();
            z.start_file("index.json", opts).unwrap();
            z.write_all(br#"{"title":"Ja test","revision":"1","format":3,"sourceLanguage":"ja"}"#)
                .unwrap();
            z.start_file("term_bank_1.json", opts).unwrap();
            z.write_all(
                r#"[["書く","かく","v5","v5",10,["to write"],1,""],
                    ["食べる","たべる","v1","v1",10,["to eat"],2,""],
                    ["本","ほん","n","",10,["book"],3,""]]"#
                    .as_bytes(),
            )
            .unwrap();
            z.finish().unwrap();
        }
        let engine =
            DictionaryEngine::open(dir.join("store").to_string_lossy().into_owned()).unwrap();
        engine
            .import_zip(path.to_string_lossy().into_owned())
            .unwrap();
        let g = engine.lookup("書いた。".to_string());
        assert_eq!(g[0].term, "書く");
        assert_eq!(g[0].matched_length, 3);
        assert_eq!(g[0].trace, ["past"]);
        let g = engine.lookup("たべなかった".to_string());
        assert_eq!(g[0].term, "食べる", "by reading");
        engine.set_book_language("ja".into());
        let g = engine.lookup("本を".to_string());
        assert_eq!(g[0].term, "本");
        drop(engine);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn install_bytes_imports_frequency_dictionary_without_reopening_path() {
        let root =
            std::env::temp_dir().join(format!("hanstat-android-dict-bytes-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let engine = DictionaryEngine::open(root.to_string_lossy().into_owned()).unwrap();

        let mut buf = std::io::Cursor::new(Vec::new());
        {
            use std::io::Write;
            let mut z = zip::ZipWriter::new(&mut buf);
            let opts = zip::write::SimpleFileOptions::default();
            z.start_file("index.json", opts).unwrap();
            z.write_all(
                br#"{"title":"JPDB Freq","revision":"2026-01-01","format":3,"frequencyMode":"occurrence-based","sourceLanguage":"ja"}"#,
            )
            .unwrap();
            z.start_file("term_meta_bank_1.json", opts).unwrap();
            z.write_all(
                r#"[["猫","freq",{"reading":"ねこ","frequency":{"value":412,"displayValue":"412"}}]]"#
                    .as_bytes(),
            )
            .unwrap();
            z.finish().unwrap();
        }
        let zip_bytes = buf.into_inner();
        let info = engine
            .install_bytes(&zip_bytes, "dictionary.zip", None)
            .unwrap();
        assert_eq!(info.title, "JPDB Freq");
        assert_eq!(info.freq_count, 1);
        assert_eq!(info.term_count, 0);

        let err = engine
            .install_bytes(b"not a zip", "dictionary.zip", None)
            .unwrap_err();
        assert!(err.to_string().contains("not a zip"), "{err}");

        drop(engine);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn freq_lang_detection_and_sort_by_id_work_without_source_language() {
        use zip::write::SimpleFileOptions;
        let root =
            std::env::temp_dir().join(format!("hanstat-android-freq-fixes-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let engine = DictionaryEngine::open(root.to_string_lossy().into_owned()).unwrap();

        let make_zip = |files: &[(&str, &[u8])]| -> Vec<u8> {
            let mut buf = std::io::Cursor::new(Vec::new());
            {
                let mut z = zip::ZipWriter::new(&mut buf);
                let opts = SimpleFileOptions::default();
                for (name, data) in files {
                    z.start_file(*name, opts).unwrap();
                    z.write_all(data).unwrap();
                }
                z.finish().unwrap();
            }
            buf.into_inner()
        };

        // 1) Japanese term dict + Japanese frequency dict with NO sourceLanguage,
        //    mixing reading-less kanji entries, kana entries, and katakana/hiragana readings.
        let ja_terms = make_zip(&[
            (
                "index.json",
                br#"{"title":"JA Terms","revision":"1","format":3,"sourceLanguage":"ja"}"#,
            ),
            (
                "term_bank_1.json",
                r#"[
                    ["学校","がっこう","", "",0,["school"],1,""],
                    ["人","ヒト","", "",0,["person"],2,""]
                ]"#
                .as_bytes(),
            ),
        ]);
        let ja_freq = make_zip(&[
            (
                "index.json",
                br#"{"title":"Novel List","revision":"1","format":3}"#,
            ),
            (
                "term_meta_bank_1.json",
                r##"[
                    ["学校","freq","#1,200"],
                    ["人","freq",{"reading":"ひと","frequency":{"value":15,"displayValue":"15㋕"}}],
                    ["食べる","freq",400],
                    ["走る","freq",500],
                    ["大きい","freq",200]
                ]"##
                .as_bytes(),
            ),
        ]);
        engine
            .install_bytes(&ja_terms, "ja_terms.zip", None)
            .unwrap();
        let ja_freq_info = engine.install_bytes(&ja_freq, "ja_freq.zip", None).unwrap();
        assert_eq!(ja_freq_info.effective_language, "Japanese");
        assert_eq!(ja_freq_info.freq_count, 5);

        engine.set_book_language("ja".into());
        let g = engine.lookup("学校".into());
        assert_eq!(g[0].freqs.len(), 1);
        assert_eq!(g[0].freqs[0].display, "#1,200");
        assert_eq!(g[0].freqs[0].value, 1200);
        // Katakana reading ヒト matches hiragana freq reading ひと.
        let g = engine.lookup("人".into());
        assert_eq!(g[0].freqs.len(), 1);
        assert_eq!(g[0].freqs[0].display, "15㋕");

        // 2) Chinese term dict with > MAX_LOOKUP_GROUPS readings + Chinese freq dict
        //    containing 1 stray kana entry among 20 Chinese entries (no sourceLanguage).
        let zh_terms = make_zip(&[
            (
                "index.json",
                br#"{"title":"ZH Terms","revision":"1","format":3,"sourceLanguage":"zh"}"#,
            ),
            (
                "term_bank_1.json",
                r#"[
                    ["行","r1","","",0,["s1"],1,""],
                    ["行","r2","","",0,["s2"],2,""],
                    ["行","r3","","",0,["s3"],3,""],
                    ["行","r4","","",0,["s4"],4,""],
                    ["行","r5","","",0,["s5"],5,""],
                    ["行","r6","","",0,["s6"],6,""],
                    ["行","xíng","","",0,["to go"],7,""]
                ]"#
                .as_bytes(),
            ),
        ]);
        let zh_freq = make_zip(&[
            (
                "index.json",
                br#"{"title":"Danmei Freq","revision":"1","format":3}"#,
            ),
            (
                "term_meta_bank_1.json",
                r#"[
                    ["行","freq",{"reading":"xíng","frequency":1}],
                    ["的","freq",2],["一","freq",3],["是","freq",4],["了","freq",5],
                    ["我","freq",6],["不","freq",7],["人","freq",8],["在","freq",9],
                    ["他","freq",10],["有","freq",11],["这","freq",12],["个","freq",13],
                    ["上","freq",14],["们","freq",15],["来","freq",16],["到","freq",17],
                    ["时","freq",18],["大","freq",19],["地","freq",20],["の","freq",99999]
                ]"#
                .as_bytes(),
            ),
        ]);
        engine
            .install_bytes(&zh_terms, "zh_terms.zip", None)
            .unwrap();
        let zh_freq_info = engine.install_bytes(&zh_freq, "zh_freq.zip", None).unwrap();
        assert_eq!(
            zh_freq_info.effective_language, "Chinese",
            "1 stray kana entry among 20 Chinese entries must not misclassify as Japanese"
        );

        // Sort by dictionary ID so the 7th reading ("xíng", rank 1) beats MAX_LOOKUP_GROUPS (6).
        engine.set_book_language("zh".into());
        engine.set_freq_sort(Some(zh_freq_info.id.clone()));
        let g = engine.lookup("行".into());
        assert_eq!(g[0].readings, vec!["xíng".to_string()]);
        assert_eq!(g[0].freqs[0].value, 1);

        drop(engine);
        let _ = fs::remove_dir_all(&root);
    }

    /// Where a popup lookup's time goes, on the real dictionaries in
    /// `YEDU_BENCH_DICTS` (imported once into `YEDU_BENCH_STORE`).
    #[test]
    #[ignore]
    fn profile_popup_lookup() {
        let (Ok(zips), Ok(store)) = (
            std::env::var("YEDU_BENCH_DICTS"),
            std::env::var("YEDU_BENCH_STORE"),
        ) else {
            return;
        };
        let engine = DictionaryEngine::open(store.clone()).unwrap();
        if engine.list().is_empty() {
            let mut files: Vec<_> = fs::read_dir(&zips)
                .unwrap()
                .map(|e| e.unwrap().path())
                .filter(|p| p.extension().is_some_and(|x| x == "zip"))
                .collect();
            files.sort_by_key(|p| fs::metadata(p).unwrap().len());
            for f in files {
                let t = std::time::Instant::now();
                let d = engine.import_zip(f.to_string_lossy().into_owned()).unwrap();
                eprintln!(
                    "import {} {:.0} ms",
                    d.title,
                    t.elapsed().as_secs_f64() * 1e3
                );
            }
        }
        let probes = [
            "说了梦话就醒了",
            "高高兴兴地回家去",
            "他帮了我一个大忙",
            "睡不着觉的晚上",
            "渡口就只剩下那盏灯了",
            "江面起雾时岸上的声音",
            "竹篮里传来一阵轻响",
            "喜不喜欢都要吃",
            "温柔的春风吹过湖面",
            "仔细听见门外的脚步声",
            "莫名其妙地笑了起来",
            "见了一面就走了",
            "经济发展的速度很快",
            "图书馆里安静极了",
            "火车站门口人山人海",
            "突然下起了一阵大雨",
            "朋友之间互相帮助",
            "学习语言需要坚持",
            "看看这本书怎么样",
            "传统文化的传承与发展",
        ];
        let matcher = crate::vocab::VocabMatcher::new(crate::vocab::VocabSnapshotInput {
            match_script_variants: true,
            match_word_forms: true,
            ..Default::default()
        });
        matcher.word_ends("渡口".into());
        let rounds = 5;
        let (mut find, mut conv, mut total) = (Vec::new(), Vec::new(), Vec::new());
        let (mut cut, mut split) = (Vec::new(), Vec::new());
        let (mut groups, mut glossaries) = (0usize, 0usize);
        for round in 0..rounds {
            for (i, p) in probes.iter().enumerate() {
                let q = format!(
                    "{p}{}",
                    char::from_u32(0x4E00 + round * 97 + i as u32).unwrap()
                );
                let t = std::time::Instant::now();
                let ends: Vec<usize> = matcher
                    .word_ends(q.clone())
                    .into_iter()
                    .map(|e| e as usize)
                    .collect();
                cut.push(t.elapsed().as_secs_f64() * 1e3);
                let mut l = engine.loaded.lock().unwrap();
                let t = std::time::Instant::now();
                let mut found = l.engine.lookup_limit(&q, MAX_LOOKUP_GROUPS, true);
                let t1 = t.elapsed();
                if !ends.is_empty() {
                    found = l.engine.with_split(found, &q, &ends);
                }
                let ts = t.elapsed();
                split.push((ts - t1).as_secs_f64() * 1e3);
                let t1 = ts;
                let out = convert(&l, &found, &q, Lang::Zh, None);
                let t2 = t.elapsed();
                drop(l);
                groups += out.len();
                glossaries += found
                    .groups
                    .iter()
                    .flat_map(|g| &g.parts)
                    .map(|p| p.glossaries.len())
                    .sum::<usize>();
                find.push(t1.as_secs_f64() * 1e3);
                conv.push((t2 - t1).as_secs_f64() * 1e3);
                total.push(t2.as_secs_f64() * 1e3);
            }
        }
        let med = |v: &mut Vec<f64>| {
            v.sort_by(|a, b| a.partial_cmp(b).unwrap());
            (v[v.len() / 2], v[v.len() * 95 / 100], v[v.len() - 1])
        };
        let n = (rounds as usize * probes.len()) as f64;
        eprintln!(
            "cut {:?} find {:?} split {:?} convert {:?} engine total {:?} | groups/lookup {:.1} glossaries decoded/lookup {:.1}",
            med(&mut cut),
            med(&mut find),
            med(&mut split),
            med(&mut conv),
            med(&mut total),
            groups as f64 / n,
            glossaries as f64 / n
        );
    }

    #[test]
    fn latin_lookup_skips_wty_non_lemma_redirects_even_past_eager_limit() {
        let root =
            std::env::temp_dir().join(format!("hanstat-de-wty-redirects-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let zip_path = root.join("wty-de-test.zip");
        {
            let file = File::create(&zip_path).unwrap();
            let mut z = zip::ZipWriter::new(file);
            let opts = zip::write::SimpleFileOptions::default();
            z.start_file("index.json", opts).unwrap();
            z.write_all(
                br#"{"title":"wty-de-test","revision":"1","format":3,"sourceLanguage":"de"}"#,
            )
            .unwrap();
            z.start_file("term_bank_1.json", opts).unwrap();
            let bank = serde_json::json!([
                [
                    "Kühe",
                    "Kühe",
                    "non-lemma",
                    "n",
                    0,
                    [["Kuh", ["Akkusativ Plural"]], ["Kuh", ["Genitiv Plural"]]],
                    0,
                    ""
                ],
                ["Kuh", "Kuh", "S Fem", "n", 0, ["sense 1"], 1, ""],
                ["Kuh", "Kuh", "S Fem", "n", 0, ["sense 2"], 2, ""],
                ["Kuh", "Kuh", "S Fem", "n", 0, ["sense 3"], 3, ""],
                ["Kuh", "Kuh", "S Fem", "n", 0, ["sense 4"], 4, ""],
                [
                    "Kuh",
                    "Kuh",
                    "non-lemma",
                    "n",
                    0,
                    [["Bulle", ["feminine"]]],
                    5,
                    ""
                ]
            ]);
            z.write_all(bank.to_string().as_bytes()).unwrap();
            z.finish().unwrap();
        }
        let engine =
            DictionaryEngine::open(root.join("dicts").to_string_lossy().into_owned()).unwrap();
        engine
            .import_zip(zip_path.to_string_lossy().into_owned())
            .unwrap();
        engine.set_book_language("de".into());

        let sent = "Sie hat die Kühe gemolken.".to_owned();
        let off = sent.find("Kühe").unwrap() as u32;
        let groups = engine.lookup_latin_in_context(sent, off, "de".into());
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].term, "Kuh");
        assert_eq!(groups[0].gender, "f");
        // Must have only the 4 real senses (never the 5th non-lemma redirect sense!).
        assert_eq!(groups[0].senses.len(), 4);
        drop(engine);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn set_language_moves_dict_and_disabled_dict_keeps_detected_language() {
        use zip::write::SimpleFileOptions;
        let root =
            std::env::temp_dir().join(format!("hanstat-android-set-lang-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let engine = DictionaryEngine::open(root.to_string_lossy().into_owned()).unwrap();

        let make_zip = |files: &[(&str, &[u8])]| -> Vec<u8> {
            let mut buf = std::io::Cursor::new(Vec::new());
            {
                let mut z = zip::ZipWriter::new(&mut buf);
                let opts = SimpleFileOptions::default();
                for (name, data) in files {
                    z.start_file(*name, opts).unwrap();
                    z.write_all(data).unwrap();
                }
                z.finish().unwrap();
            }
            buf.into_inner()
        };

        let fr_zip = make_zip(&[
            (
                "index.json",
                br#"{"title":"FleLex_B","revision":"1","format":3}"#,
            ),
            (
                "term_meta_bank_1.json",
                r#"[["maison","freq",42],["château","freq",800],["garçon","freq",300]]"#.as_bytes(),
            ),
        ]);
        let info = engine.install_bytes(&fr_zip, "flelex.zip", None).unwrap();
        assert_eq!(info.effective_language, "French");
        assert_eq!(info.language_override, "");

        // Disabling keeps its detected language (does not jump back to Chinese).
        let after_disable = engine.set_enabled(info.id.clone(), false).unwrap();
        assert_eq!(after_disable[0].effective_language, "French");

        // Re-enable and manually move to Spanish, then reset back to auto.
        let after_move = engine
            .set_language(info.id.clone(), Some("es".into()))
            .unwrap();
        assert_eq!(after_move[0].effective_language, "Spanish");
        assert_eq!(after_move[0].language_override, "es");

        let after_reset = engine.set_language(info.id.clone(), None).unwrap();
        assert_eq!(after_reset[0].effective_language, "French");
        assert_eq!(after_reset[0].language_override, "");

        drop(engine);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn lookup_in_popup_resolves_bilingual_gloss_and_monolingual_examples() {
        use zip::write::SimpleFileOptions;
        let root =
            std::env::temp_dir().join(format!("hanstat-android-popup-ctx-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let engine = DictionaryEngine::open(root.to_string_lossy().into_owned()).unwrap();

        let make_zip = |index_json: &str, bank_json: &str| -> Vec<u8> {
            let mut buf = std::io::Cursor::new(Vec::new());
            {
                let mut z = zip::ZipWriter::new(&mut buf);
                let opts = SimpleFileOptions::default();
                z.start_file("index.json", opts).unwrap();
                z.write_all(index_json.as_bytes()).unwrap();
                z.start_file("term_bank_1.json", opts).unwrap();
                z.write_all(bank_json.as_bytes()).unwrap();
                z.finish().unwrap();
            }
            buf.into_inner()
        };

        let de_en = make_zip(
            r#"{"title":"wty-de-en","revision":"1","format":3,"sourceLanguage":"de","targetLanguage":"en"}"#,
            r#"[["Gift","","n n","n",0,["poison"],1,""],["anrufen","","v","v",0,["to call"],2,""]]"#,
        );
        let en_en = make_zip(
            r#"{"title":"wty-en-en","revision":"1","format":3,"sourceLanguage":"en","targetLanguage":"en"}"#,
            r#"[["gift","","n","n",0,["a present"],1,""],["poison","","n","n",0,["a toxin"],2,""]]"#,
        );
        let de_info = engine.install_bytes(&de_en, "de-en.zip", None).unwrap();
        let _en_info = engine.install_bytes(&en_en, "en-en.zip", None).unwrap();
        engine.set_book_language("de".into());

        // Tapping "gift" inside a wty-de-en English gloss resolves as English.
        let r_en = engine.lookup_in_popup(
            "a gift or poison".into(),
            2,
            "de".into(),
            Some(de_info.id.clone()),
            false,
            false,
        );
        assert_eq!(r_en.resolved_lang, "en");
        assert_eq!(r_en.groups.len(), 1);
        assert_eq!(r_en.groups[0].term, "gift");

        // Tapping "ruft" inside a German example sentence resolves separable verb in German.
        let sent = "Er ruft seine Mutter an.".to_owned();
        let r_de = engine.lookup_in_popup(
            sent.clone(),
            sent.find("ruft").unwrap() as u32,
            "de".into(),
            Some(de_info.id.clone()),
            false,
            true,
        );
        assert_eq!(r_de.resolved_lang, "de");
        assert_eq!(r_de.groups[0].term, "anrufen");

        // Explicit link inside wty-de-en resolves in German.
        let r_link =
            engine.lookup_in_popup("Gift".into(), 0, "de".into(), Some(de_info.id), true, false);
        assert_eq!(r_link.resolved_lang, "de");
        assert_eq!(r_link.groups[0].term, "Gift");

        drop(engine);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn korean_grammar_explanation_combines_steps_notes_and_dict_glosses() {
        let root = std::env::temp_dir().join(format!("hanstat-ko-gram-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let engine = DictionaryEngine::open(root.to_string_lossy().into_owned()).unwrap();

        let make_zip = |index_json: &str, bank_json: &str| -> Vec<u8> {
            use std::io::Write;
            use zip::write::SimpleFileOptions;
            let mut buf = std::io::Cursor::new(Vec::new());
            {
                let mut z = zip::ZipWriter::new(&mut buf);
                let opts = SimpleFileOptions::default();
                z.start_file("index.json", opts).unwrap();
                z.write_all(index_json.as_bytes()).unwrap();
                z.start_file("term_bank_1.json", opts).unwrap();
                z.write_all(bank_json.as_bytes()).unwrap();
                z.finish().unwrap();
            }
            buf.into_inner()
        };

        let ko_zip = make_zip(
            r#"{"title":"KRDICT EN","revision":"1","format":3,"sourceLanguage":"ko","targetLanguage":"en"}"#,
            r#"[
                ["먹다","","v","v",0,["to eat"],1,""],
                ["-었-","","","",0,["A prefinal ending indicating past tense."],2,""],
                ["-어요","","","",0,["A polite informal sentence-final ending."],3,""]
            ]"#,
        );
        engine.install_bytes(&ko_zip, "krdict.zip", None).unwrap();
        engine.set_book_language("ko".into());

        let exp = engine.explain_korean_grammar(
            "먹었어요".into(),
            "먹다".into(),
            vec!["-아/어요".into(), "-았/었-".into()],
        );
        assert_eq!(exp.steps.first().map(|s| s.from.as_str()), Some("먹다"));
        assert_eq!(exp.steps.last().map(|s| s.to.as_str()), Some("먹었어요"));
        assert_eq!(exp.notes.len(), 2);
        assert_eq!(exp.notes[0].label, "-았/었-");
        assert_eq!(exp.notes[0].nikl_level, Some(1));
        assert_eq!(exp.notes[0].dict_glosses.len(), 1);
        assert_eq!(exp.notes[0].dict_glosses[0].headword, "-었-");
        assert!(exp.notes[0].dict_glosses[0].summary.contains("past tense"));
        assert_eq!(exp.notes[1].label, "-아/어요");
        assert_eq!(exp.notes[1].dict_glosses.len(), 1);
        assert_eq!(exp.notes[1].dict_glosses[0].headword, "-어요");

        // Tapping an ending query inside popup resolves it in Korean.
        let nested = engine.lookup_in_popup("-었-".into(), 0, "ko".into(), None, true, false);
        assert_eq!(nested.resolved_lang, "ko");
        assert_eq!(nested.groups.len(), 1);
        assert_eq!(nested.groups[0].term, "-었-");

        drop(engine);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn korean_paragraph_lookup_respects_exact_offset_and_particles() {
        use crate::korean::{KiwiToken, KoreanMorphology, set_korean_morphology};
        use crate::vocab::{VocabMatcher, VocabSnapshotInput};
        use std::io::Write;
        use zip::write::SimpleFileOptions;

        struct FakeKiwi;
        impl KoreanMorphology for FakeKiwi {
            fn analyze(
                &self,
                _: Vec<String>,
                paragraphs: Vec<String>,
            ) -> Result<Vec<Vec<KiwiToken>>, crate::ReaderError> {
                if paragraphs.as_slice() != ["계곡으로"] {
                    return Err(crate::ReaderError::Open {
                        detail: "unhandled paragraph".into(),
                    });
                }
                Ok(vec![vec![
                    KiwiToken {
                        form: "계곡".into(),
                        tag: 1, // NNG
                        position: 0,
                        length: 2,
                        sentence: 0,
                    },
                    KiwiToken {
                        form: "으로".into(),
                        tag: 43, // JKB
                        position: 2,
                        length: 2,
                        sentence: 0,
                    },
                ]])
            }
        }
        struct ResetKiwi;
        impl Drop for ResetKiwi {
            fn drop(&mut self) {
                set_korean_morphology(None);
            }
        }
        let own = crate::korean::MORPHOLOGY_IN_TEST.lock();
        let _own = own.unwrap_or_else(|e| e.into_inner());
        set_korean_morphology(Some(Arc::new(FakeKiwi)));
        let _reset = ResetKiwi;

        let root = std::env::temp_dir().join(format!("hanstat-ko-para-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let engine = DictionaryEngine::open(root.to_string_lossy().into_owned()).unwrap();

        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut z = zip::ZipWriter::new(&mut buf);
            let opts = SimpleFileOptions::default();
            z.start_file("index.json", opts).unwrap();
            z.write_all(
                br#"{"title":"KRDICT EN","revision":"1","format":3,"sourceLanguage":"ko","targetLanguage":"en"}"#,
            )
            .unwrap();
            z.start_file("term_bank_1.json", opts).unwrap();
            z.write_all(
                r#"[
                    ["계곡","","n","n",0,["valley"],1,""],
                    ["곡","","n","n",0,["tune"],2,""],
                    ["으로","","pn","",0,["toward; by means of"],3,""],
                    ["로","","pn","",0,["toward"],4,""]
                ]"#
                .as_bytes(),
            )
            .unwrap();
            z.finish().unwrap();
        }
        engine
            .install_bytes(&buf.into_inner(), "krdict.zip", None)
            .unwrap();
        engine.set_book_language("ko".into());
        let matcher = VocabMatcher::new(VocabSnapshotInput::default());

        // Offset 0 ('계'): morpheme start -> matches 계곡 (len 2).
        let at_start = engine.lookup_in_paragraph_context(
            "계곡으로".into(),
            0,
            "ko".into(),
            Some(matcher.clone()),
        );
        assert_eq!(at_start[0].term, "계곡");
        assert_eq!(at_start[0].matched_length, 2);

        // Offset 1 ('곡'): middle of 계곡 -> exact-offset lookup (곡, NOT 계곡 with len 1).
        let at_inner = engine.lookup_in_paragraph_context(
            "계곡으로".into(),
            1,
            "ko".into(),
            Some(matcher.clone()),
        );
        assert_eq!(at_inner[0].term, "곡");
        assert_eq!(at_inner[0].matched_length, 1);

        // Offset 2 ('으'): attached particle 으로 is directly selectable.
        let at_particle = engine.lookup_in_paragraph_context(
            "계곡으로".into(),
            2,
            "ko".into(),
            Some(matcher.clone()),
        );
        assert_eq!(at_particle[0].term, "으로");
        assert_eq!(at_particle[0].matched_length, 2);

        // Offset 3 ('로'): second syllable of particle.
        let at_last =
            engine.lookup_in_paragraph_context("계곡으로".into(), 3, "ko".into(), Some(matcher));
        assert_eq!(at_last[0].term, "로");
        assert_eq!(at_last[0].matched_length, 1);

        drop(engine);
        let _ = fs::remove_dir_all(&root);
    }
}
