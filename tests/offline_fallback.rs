//! Verifies that Chinese, Korean, and Japanese books analyse cleanly with an
//! empty `HANSTAT_MODEL_DIR` (zero automatic network downloads) and produce
//! distinct fallback cache identities so downloading the full model later
//! automatically invalidates fallback cache entries.

use hanstat::analyze::analyze_book;
use hanstat::extract::{Book, Section, SectionKind};
use hanstat::segment::{self, SegmenterKind};
use hanstat_reading_core::lang::Lang;

#[test]
fn cjk_books_analyse_with_builtin_fallbacks_when_model_dir_is_empty() {
    let empty_models = tempfile::tempdir().expect("tempdir");
    // Dedicated integration test binary: isolated process, safe to set env var.
    unsafe {
        std::env::set_var("HANSTAT_MODEL_DIR", empty_models.path());
    }

    assert_eq!(segment::model_identity(SegmenterKind::Auto), "jieba");
    assert_eq!(segment::model_identity(SegmenterKind::Ltp), "jieba");
    assert_eq!(
        segment::model_identity(SegmenterKind::Kiwi),
        "korean-fallback"
    );
    assert_eq!(
        segment::model_identity(SegmenterKind::Sudachi),
        "japanese-fallback"
    );

    let cases = [
        (Lang::Zh, SegmenterKind::Auto, "夜深了，我还想再读一页书。"),
        (
            Lang::Ko,
            SegmenterKind::Kiwi,
            "밤이 깊었지만 한 페이지만 더 읽고 싶어요.",
        ),
        (
            Lang::Ja,
            SegmenterKind::Sudachi,
            "夜が更けても、もう一ページだけ読みたい。",
        ),
    ];

    for (lang, kind, text) in cases {
        let book = Book {
            title: Some(format!("Offline {}", lang.name())),
            format: "txt",
            lang,
            locale: None,
            cover: None,
            sections: vec![Section {
                label: "Ch 1".into(),
                kind: SectionKind::Body,
                paragraphs: vec![text.into()],
                href: None,
            }],
            notes: vec![],
        };
        let prep = analyze_book(&book, kind, &[], &[], &|_, _| {})
            .unwrap_or_else(|e| panic!("{} offline fallback failed: {e}", lang.name()));
        assert_eq!(prep.stats.len(), 1);
        assert!(
            !prep.stats[0].words.is_empty(),
            "{} fallback produced zero words",
            lang.name()
        );
    }

    // Confirm zero model files were downloaded into HANSTAT_MODEL_DIR.
    assert_eq!(
        std::fs::read_dir(empty_models.path()).unwrap().count(),
        0,
        "analysis must never download models automatically"
    );
}
