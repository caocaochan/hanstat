//! Word segmentation on the desktop: the shared segmenters of
//! [`hanstat_analysis::segment`] with the LTP model from the model folder,
//! downloaded on first use.

pub use hanstat_analysis::segment::*;

use crate::models;
use crate::script::Variant;

/// Load (once) the LTP model, downloading it first if needed. Call from a background thread.
pub fn ltp_model() -> Result<&'static ltp::CWSModel, String> {
    if let Some(m) = loaded_ltp() {
        return Ok(m);
    }
    let dir = models::LTP.ensure(&|_, _| {})?;
    load_ltp_file(&dir.join("cws_model.bin"))
}

/// A segmenter of `kind` (see [`Segmenter::new`]), loading the model it
/// needs first.
pub fn new(
    kind: SegmenterKind,
    user_words: &[String],
    variant: Variant,
) -> Result<Segmenter, String> {
    if matches!(kind.resolve(variant), SegmenterKind::Ltp) {
        ltp_model()?;
    }
    Segmenter::new(kind, user_words, variant)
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
/// the analysis cache: the model `kind` is expected to load, without loading
/// it.
pub fn model_identity(kind: SegmenterKind) -> String {
    match kind {
        // Its dictionary is part of the jieba-rs crate, whose version is in
        // the cache's build fingerprint.
        SegmenterKind::Jieba => "jieba".to_owned(),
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
