//! Default starter Yomitan dictionaries shared by desktop and Android.

use hanstat_reading_core::lang::Lang;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DefaultDict {
    pub id: &'static str,
    pub title: &'static str,
    pub lang: Lang,
    pub subtitle: &'static str,
    pub url: &'static str,
    pub match_tokens: &'static [&'static str],
}

/// Starter dictionaries in display order (Chinese, Korean, Japanese).
pub const ALL: &[DefaultDict] = &[
    DefaultDict {
        id: "cc-cedict",
        title: "CC-CEDICT",
        lang: Lang::Zh,
        subtitle: "Chinese–English · MarvNC (CC BY-SA 4.0)",
        url: "https://github.com/MarvNC/cc-cedict-yomitan/releases/latest/download/CC-CEDICT.zip",
        match_tokens: &["cc-cedict", "cedict"],
    },
    DefaultDict {
        id: "krdict-en",
        title: "KRDICT EN",
        lang: Lang::Ko,
        subtitle: "Korean–English with examples · Lyroxide v2.0.0",
        url: "https://github.com/Lyroxide/yomitan-ko-dic/releases/download/2.0.0/KO-EN.KRDICT.261203.zip",
        match_tokens: &["krdict", "한국어기초사전"],
    },
    DefaultDict {
        id: "ko-ipa",
        title: "Korean Pronunciation",
        lang: Lang::Ko,
        subtitle: "Korean IPA pronunciations · Lyroxide v2.0.0",
        url: "https://github.com/Lyroxide/yomitan-ko-dic/releases/download/2.0.0/IPA.Korean.Pronunciation.261203.zip",
        match_tokens: &["pronunciation", "발음", "ipa"],
    },
    DefaultDict {
        id: "jitendex",
        title: "Jitendex",
        lang: Lang::Ja,
        subtitle: "Japanese–English · Stephen Kraus (CC BY-SA 4.0)",
        url: "https://github.com/stephenmk/stephenmk.github.io/releases/latest/download/jitendex-yomitan.zip",
        match_tokens: &["jitendex", "jmdict"],
    },
];

pub const DEFAULT_ZH: (&str, &str) = (ALL[0].title, ALL[0].url);
pub const KO_DEFAULTS: [(&str, &str); 2] = [(ALL[1].title, ALL[1].url), (ALL[2].title, ALL[2].url)];
pub const JA_DEFAULTS: [(&str, &str); 1] = [(ALL[3].title, ALL[3].url)];

pub fn for_lang(lang: Lang) -> &'static [(&'static str, &'static str)] {
    match lang {
        Lang::Zh => std::slice::from_ref(&DEFAULT_ZH),
        Lang::Ko => &KO_DEFAULTS,
        Lang::Ja => &JA_DEFAULTS,
    }
}
