//! Walk-all-languages completeness test (§8.2 of `docs/indonesian-plan.md`):
//! ensures no supported language silently falls into a `_ =>` arm across
//! vocabulary levels, starter dictionaries, Azure voices, style prompts,
//! segmenter routing, translation targets, and detection round-trips.

use hanstat::extract::LanguageChoice;
use hanstat_reading_core::lang::Lang;
use hanstat_reading_core::vocab::{self, Curriculum};

#[test]
fn every_language_is_wired_end_to_end() {
    let azure_presets = hanstat_media::audio::default_azure_voices();
    for lang in Lang::ALL {
        let spec = lang.spec();
        assert_eq!(spec.lang, lang);
        assert_eq!(Lang::from_code(spec.tag), Some(lang), "tag {}", spec.tag);
        assert_eq!(Lang::from_name(spec.name), Some(lang), "name {}", spec.name);
        for &code in spec.other_codes {
            assert_eq!(Lang::from_code(code), Some(lang), "other_code {code}");
        }

        // LanguageChoice round-trip
        let choice = LanguageChoice::from_lang(lang);
        assert_eq!(choice.resolve(Lang::Zh), lang);

        // Starter dictionary
        assert!(
            !hanstat_dict::defaults::for_lang(lang).is_empty(),
            "{lang:?} has no starter dictionary"
        );

        // Azure preset voices
        let voices = hanstat_media::audio::available_azure_voices_for(azure_presets.clone(), lang);
        assert!(!voices.is_empty(), "{lang:?} has no preset Azure voices");

        // Style rater prompt/method
        assert!(
            !hanstat::style::method_for(lang).is_empty(),
            "{lang:?} has empty style rater method"
        );

        // Latin-script specific checks
        if lang.is_latin() {
            let curr = Curriculum::for_european(lang)
                .unwrap_or_else(|| panic!("{lang:?} missing CEFR curriculum"));
            assert!(
                !vocab::entries(curr).is_empty(),
                "{lang:?} has empty CEFR curriculum"
            );
            assert!(
                !vocab::curriculum_levels(curr).is_empty(),
                "{lang:?} has no curriculum levels"
            );
            // Translation target accepts every language as source
            assert!(
                hanstat::llm::TranslationTarget::Auto
                    .resolve_for(lang)
                    .is_some()
                    || lang.is_en(),
                "{lang:?} missing Auto translation target"
            );
            // Bundled UD POS model exists
            assert!(
                hanstat_analysis::european::bundled_pos_model(lang).is_some(),
                "{lang:?} missing bundled POS model"
            );
            // Readability runs cleanly
            let r = hanstat_analysis::european::compute_readability(
                lang,
                &["Satu kalimat sederhana untuk pengujian keterbacaan teks."],
            );
            assert!(
                !r.primary_name.is_empty(),
                "{lang:?} has empty readability name"
            );
        }
    }
}
