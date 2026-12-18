//! Word segmentation on the desktop: the shared segmenters of
//! [`hanstat_analysis::segment`] with the LTP model from the model folder.
//! Models are never downloaded automatically; when LTP is not cached,
//! callers fall back to bundled Jieba until the user downloads LTP.

pub use hanstat_analysis::segment::*;

use crate::models;
use crate::script::Variant;

/// Load (once) the LTP model from local cache. Never downloads automatically.
pub fn ltp_model() -> Result<&'static ltp::CWSModel, String> {
    if let Some(m) = loaded_ltp() {
        return Ok(m);
    }
    if !models::LTP.is_cached() {
        return Err(
            "LTP Chinese segmentation model is not downloaded. Download it from Settings → Storage or the Setup Wizard."
                .to_owned(),
        );
    }
    let dir = models::LTP.dir();
    load_ltp_file(&dir.join("cws_model.bin"))
}

/// Resolve `kind` for `variant`, falling back from LTP to bundled Jieba when
/// the LTP model has not been downloaded yet.
pub fn resolve_available(kind: SegmenterKind, variant: Variant) -> SegmenterKind {
    let resolved = kind.resolve(variant);
    if matches!(resolved, SegmenterKind::Ltp) && !models::LTP.is_cached() {
        SegmenterKind::Jieba
    } else {
        resolved
    }
}

/// A segmenter of `kind` (see [`Segmenter::new`]), loading a cached model if
/// needed and falling back to Jieba when LTP is not downloaded.
pub fn new(
    kind: SegmenterKind,
    user_words: &[String],
    variant: Variant,
) -> Result<Segmenter, String> {
    let effective = resolve_available(kind, variant);
    if matches!(effective, SegmenterKind::Ltp) {
        ltp_model()?;
    }
    Segmenter::new(effective, user_words, variant)
}

/// The downloadable model a segmenter needs, if any.
pub fn model_for(kind: SegmenterKind) -> Option<&'static models::Model> {
    match kind {
        SegmenterKind::Ltp | SegmenterKind::Auto => Some(&models::LTP),
        SegmenterKind::Jieba => None,
        SegmenterKind::Kiwi => models::KIWI.as_ref(),
        SegmenterKind::Sudachi => Some(&models::SUDACHI),
        SegmenterKind::European => None,
    }
}

/// What tells one version of a concrete segmenter's model from another, for
/// the analysis cache: reflects whether the model is currently cached so that
/// downloading a model later automatically invalidates fallback cache entries.
pub fn model_identity(kind: SegmenterKind) -> String {
    match kind {
        // Its dictionary is part of the jieba-rs crate, whose version is in
        // the cache's build fingerprint.
        SegmenterKind::Jieba => "jieba".to_owned(),
        SegmenterKind::Kiwi if !models::KIWI.as_ref().is_some_and(|m| m.is_cached()) => {
            "korean-fallback".to_owned()
        }
        SegmenterKind::Sudachi if !models::SUDACHI.is_cached() => "japanese-fallback".to_owned(),
        SegmenterKind::Ltp | SegmenterKind::Auto if !models::LTP.is_cached() => "jieba".to_owned(),
        // Pinned downloads: the id and the checksum of every file.
        k => model_for(k).map_or_else(String::new, |m| {
            let mut s = m.id.to_owned();
            for f in m.files {
                s.push(' ');
                s.push_str(f.sha256);
            }
            s
        }),
    }
}
