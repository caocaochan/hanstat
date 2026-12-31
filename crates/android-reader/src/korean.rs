//! Korean book analysis with Kiwi, as on the desktop. The desktop calls
//! Kiwi's C API from a downloaded library; Android cannot load downloaded
//! code, so the app bundles Kiwi's Java binding (the same 0.26.0 native
//! core) and lends it to Rust as a [`KoreanMorphology`]. Both use the same
//! model files (downloaded on demand), build and match options, and the
//! shared counting in [`hanstat_analysis::korean`].

use crate::ReaderError;
use hanstat_analysis::korean::{self, Morpheme, RawMorpheme};
use std::path::Path;
use std::sync::{Arc, RwLock};

/// One morpheme as Kiwi's Java binding reports it (`Kiwi.Token`).
#[derive(Clone, Debug, uniffi::Record)]
pub struct KiwiToken {
    pub form: String,
    /// `Kiwi.POSTag` byte (irregular conjugation in the high bit).
    pub tag: i8,
    /// Start and length in UTF-16 units of the text that was analysed.
    pub position: u32,
    pub length: u32,
    pub sentence: i32,
}

/// Kiwi as the app provides it. `analyze` runs Kiwi, built with
/// `user_words` as proper nouns ([`KiwiSettings`]), on each paragraph and
/// returns each one's tokens in order.
#[uniffi::export(with_foreign)]
pub trait KoreanMorphology: Send + Sync {
    fn analyze(
        &self,
        user_words: Vec<String>,
        paragraphs: Vec<String>,
    ) -> Result<Vec<Vec<KiwiToken>>, ReaderError>;
}

impl From<uniffi::UnexpectedUniFFICallbackError> for ReaderError {
    fn from(e: uniffi::UnexpectedUniFFICallbackError) -> Self {
        ReaderError::Open { detail: e.reason }
    }
}

static MORPHOLOGY: RwLock<Option<Arc<dyn KoreanMorphology>>> = RwLock::new(None);

/// Held by tests that set it or need it unset: they run at the same time.
#[cfg(test)]
pub(crate) static MORPHOLOGY_IN_TEST: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Lend Kiwi to Korean analysis once its model is loaded, or take it back.
#[uniffi::export]
pub fn set_korean_morphology(morphology: Option<Arc<dyn KoreanMorphology>>) {
    *MORPHOLOGY.write().unwrap_or_else(|e| e.into_inner()) = morphology;
}

#[uniffi::export]
pub fn korean_morphology_ready() -> bool {
    MORPHOLOGY
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .is_some()
}

pub(crate) fn morphology() -> Option<Arc<dyn KoreanMorphology>> {
    MORPHOLOGY.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// How the desktop builds and runs Kiwi, in the Java binding's terms.
#[derive(Clone, Debug, uniffi::Record)]
pub struct KiwiSettings {
    /// `KiwiBuilder.BuildOption` bits.
    pub build_options: i32,
    /// `KiwiBuilder.ModelType.cong`.
    pub model_type: i32,
    /// `Kiwi.Match` bits.
    pub match_options: i32,
    /// `Kiwi.POSTag.nnp`.
    pub user_word_tag: i8,
    pub user_word_score: f32,
    pub dialect_cost: f32,
    pub typo_cost_threshold: f32,
}

#[uniffi::export]
pub fn kiwi_settings() -> KiwiSettings {
    KiwiSettings {
        // The C API's 0x40f is the CoNg model type (0x400) over these bits.
        build_options: korean::BUILD_OPTIONS & 0xff,
        model_type: korean::BUILD_OPTIONS >> 8,
        match_options: korean::MATCH_OPTIONS,
        user_word_tag: 2,
        user_word_score: korean::USER_WORD_SCORE,
        dialect_cost: 3.0,
        typo_cost_threshold: korean::TYPO_COST_THRESHOLD,
    }
}

/// The text to give Kiwi for `paragraph`: NFC per grapheme, as the desktop
/// gives it, so token positions map back with the same table.
#[uniffi::export]
pub fn kiwi_input(paragraph: String) -> String {
    kiwi_text(&paragraph)
}

fn kiwi_text(paragraph: &str) -> String {
    let (mut utf16, _, _) = korean::mapped_input(paragraph);
    utf16.pop();
    String::from_utf16_lossy(&utf16)
}

/// `Kiwi.POSTag` names, as Kiwi's own `tagToString` spells them.
const TAGS: [&str; 59] = [
    "UNK",
    "NNG",
    "NNP",
    "NNB",
    "VV",
    "VA",
    "MAG",
    "NR",
    "NP",
    "VX",
    "MM",
    "MAJ",
    "IC",
    "XPN",
    "XSN",
    "XSV",
    "XSA",
    "XSM",
    "XR",
    "VCP",
    "VCN",
    "SF",
    "SP",
    "SS",
    "SSO",
    "SSC",
    "SE",
    "SO",
    "SW",
    "SB",
    "SL",
    "SH",
    "SN",
    "W_URL",
    "W_EMAIL",
    "W_MENTION",
    "W_HASHTAG",
    "W_SERIAL",
    "W_EMOJI",
    "JKS",
    "JKC",
    "JKG",
    "JKO",
    "JKB",
    "JKV",
    "JKQ",
    "JX",
    "JC",
    "EP",
    "EF",
    "EC",
    "ETN",
    "ETM",
    "Z_CODA",
    "Z_SIOT",
    "USER0",
    "USER1",
    "USER2",
    "USER3",
];

fn tag_name(tag: i8) -> String {
    let byte = tag as u8;
    let base = TAGS.get((byte & 0x7f) as usize).copied().unwrap_or("UNK");
    if byte & 0x80 != 0 {
        format!("{base}-I")
    } else {
        base.to_owned()
    }
}

/// Analyse a book's paragraphs with the lent Kiwi, a section at a time.
pub(crate) fn analyzer(
    morphology: Arc<dyn KoreanMorphology>,
    names: &[String],
) -> impl Fn(&[String]) -> Result<Vec<Vec<Morpheme>>, String> + use<> {
    let words = korean::user_words(names);
    move |paragraphs: &[String]| {
        let inputs: Vec<String> = paragraphs.iter().map(|p| kiwi_text(p)).collect();
        let results = morphology
            .analyze(words.clone(), inputs)
            .map_err(|e| e.to_string())?;
        if results.len() != paragraphs.len() {
            return Err("Kiwi returned a different number of paragraphs".to_owned());
        }
        paragraphs
            .iter()
            .zip(results)
            .map(|(text, tokens)| {
                korean::morphemes_from_spans(
                    text,
                    tokens.into_iter().map(|t| RawMorpheme {
                        form: t.form,
                        tag: tag_name(t.tag),
                        position: t.position as usize,
                        length: t.length as usize,
                        sentence: t.sentence,
                    }),
                )
            })
            .collect()
    }
}

/// The Kiwi model archive the desktop downloads and the files it keeps.
#[derive(Clone, Debug, uniffi::Record)]
pub struct KiwiModelSpec {
    pub archive_name: String,
    pub url: String,
    pub sha256: String,
    pub size: u64,
    pub unpacked_size: u64,
}

#[uniffi::export]
pub fn kiwi_model_spec() -> KiwiModelSpec {
    let f = &hanstat_media::models::KIWI_WEIGHTS;
    let unpacked_size = match f.unpack {
        hanstat_media::models::Unpack::TarGz(ms) => ms.iter().map(|m| m.size).sum(),
        _ => f.size,
    };
    KiwiModelSpec {
        archive_name: f.name.to_owned(),
        url: f.url.to_owned(),
        sha256: f.sha256.to_owned(),
        size: f.size,
        unpacked_size,
    }
}

/// Whether `dir` holds every model file at its expected size.
#[uniffi::export]
pub fn kiwi_model_complete(dir: String) -> bool {
    hanstat_media::models::KIWI_WEIGHTS.is_present(Path::new(&dir))
}

/// Unpack the downloaded (and checksum-verified) archive's model files
/// into `dir`, replacing what is there, then delete the archive.
#[uniffi::export]
pub fn install_kiwi_model(archive: String, dir: String) -> Result<(), ReaderError> {
    install(Path::new(&archive), Path::new(&dir)).map_err(|detail| ReaderError::Open { detail })
}

fn install(archive: &Path, dir: &Path) -> Result<(), String> {
    let hanstat_media::models::Unpack::TarGz(members) = hanstat_media::models::KIWI_WEIGHTS.unpack
    else {
        return Err("Kiwi weights spec is not a tar.gz archive".into());
    };
    let part = dir.with_extension("part");
    let _ = std::fs::remove_dir_all(&part);
    hanstat_media::models::unpack_tar_gz_members(archive, &part, members)?;
    let _ = std::fs::remove_dir_all(dir);
    std::fs::rename(&part, dir).map_err(|e| format!("Cannot move the Kiwi model: {e}"))?;
    let _ = std::fs::remove_file(archive);
    Ok(())
}

/// Format a Kiwi grammar form as a learner reads it (shared `hanstat_analysis::korean::grammar_form`).
#[uniffi::export]
pub fn korean_grammar_form(form: String, tag: String) -> String {
    hanstat_analysis::korean::grammar_form(&form, &tag)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tag_names_follow_kiwi() {
        assert_eq!(tag_name(1), "NNG");
        assert_eq!(tag_name(52), "ETM");
        assert_eq!(tag_name(-124), "VV-I");
        assert_eq!(tag_name(-112), "XSA-I");
        assert_eq!(tag_name(50), "EC");
        assert_eq!(kiwi_settings().build_options, 15);
        assert_eq!(kiwi_settings().model_type, 4);
    }

    #[test]
    fn spans_map_back_through_decomposed_hangul() {
        use unicode_normalization::UnicodeNormalization;
        let nfd: String = "😀 꽃을".nfd().collect();
        let input = kiwi_text(&nfd);
        assert_eq!(input, "😀 꽃을");
        struct Fake;
        impl KoreanMorphology for Fake {
            fn analyze(
                &self,
                _: Vec<String>,
                paragraphs: Vec<String>,
            ) -> Result<Vec<Vec<KiwiToken>>, ReaderError> {
                assert_eq!(paragraphs, ["😀 꽃을"]);
                Ok(vec![vec![
                    KiwiToken {
                        form: "꽃".into(),
                        tag: 1,
                        position: 3,
                        length: 1,
                        sentence: 0,
                    },
                    KiwiToken {
                        form: "을".into(),
                        tag: 42,
                        position: 4,
                        length: 1,
                        sentence: 0,
                    },
                ]])
            }
        }
        let analyze = analyzer(Arc::new(Fake), &[]);
        let tokens = analyze(std::slice::from_ref(&nfd)).unwrap().remove(0);
        assert_eq!(tokens[0].bytes.start, "😀 ".len());
        assert_eq!(nfd[tokens[0].bytes.clone()].nfc().collect::<String>(), "꽃");
        assert_eq!(tokens[1].tag, "JKO");
        assert_eq!(tokens[1].bytes.end, nfd.len());
    }
}
