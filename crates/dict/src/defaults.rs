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

/// Starter dictionaries in display order (Chinese, Korean, Japanese, English, German, French, Spanish).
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
    DefaultDict {
        id: "wty-en-en",
        title: "Kaikki EN→EN",
        lang: Lang::En,
        subtitle: "English monolingual · Wiktionary/Kaikki (CC BY-SA 4.0)",
        url: "https://huggingface.co/datasets/daxida/wty-release/resolve/main/latest/dict/en/en/wty-en-en.zip?download=true",
        match_tokens: &["wty-en-en", "kty-en-en"],
    },
    DefaultDict {
        id: "wty-en-ipa",
        title: "Kaikki EN IPA",
        lang: Lang::En,
        subtitle: "English IPA pronunciations · Wiktionary/Kaikki (CC BY-SA 4.0)",
        url: "https://huggingface.co/datasets/daxida/wty-release/resolve/main/latest/dict/all/en/wty-en-ipa.zip?download=true",
        match_tokens: &["wty-en-ipa", "kty-en-ipa"],
    },
    DefaultDict {
        id: "wty-de-en",
        title: "Kaikki DE→EN",
        lang: Lang::De,
        subtitle: "German–English · Wiktionary/Kaikki (CC BY-SA 4.0)",
        url: "https://huggingface.co/datasets/daxida/wty-release/resolve/main/latest/dict/de/en/wty-de-en.zip?download=true",
        match_tokens: &["wty-de-en", "kty-de-en"],
    },
    DefaultDict {
        id: "wty-de-de",
        title: "Kaikki DE→DE",
        lang: Lang::De,
        subtitle: "German monolingual · Wiktionary/Kaikki (CC BY-SA 4.0)",
        url: "https://huggingface.co/datasets/daxida/wty-release/resolve/main/latest/dict/de/de/wty-de-de.zip?download=true",
        match_tokens: &["wty-de-de", "kty-de-de"],
    },
    DefaultDict {
        id: "wty-de-ipa",
        title: "Kaikki DE IPA",
        lang: Lang::De,
        subtitle: "German IPA pronunciations · Wiktionary/Kaikki (CC BY-SA 4.0)",
        url: "https://huggingface.co/datasets/daxida/wty-release/resolve/main/latest/dict/all/de/wty-de-ipa.zip?download=true",
        match_tokens: &["wty-de-ipa", "kty-de-ipa"],
    },
    DefaultDict {
        id: "wty-fr-en",
        title: "Kaikki FR→EN",
        lang: Lang::Fr,
        subtitle: "French–English · Wiktionary/Kaikki (CC BY-SA 4.0)",
        url: "https://huggingface.co/datasets/daxida/wty-release/resolve/main/latest/dict/fr/en/wty-fr-en.zip?download=true",
        match_tokens: &["wty-fr-en", "kty-fr-en"],
    },
    DefaultDict {
        id: "wty-fr-fr",
        title: "Kaikki FR→FR",
        lang: Lang::Fr,
        subtitle: "French monolingual · Wiktionary/Kaikki (CC BY-SA 4.0)",
        url: "https://huggingface.co/datasets/daxida/wty-release/resolve/main/latest/dict/fr/fr/wty-fr-fr.zip?download=true",
        match_tokens: &["wty-fr-fr", "kty-fr-fr"],
    },
    DefaultDict {
        id: "wty-fr-ipa",
        title: "Kaikki FR IPA",
        lang: Lang::Fr,
        subtitle: "French IPA pronunciations · Wiktionary/Kaikki (CC BY-SA 4.0)",
        url: "https://huggingface.co/datasets/daxida/wty-release/resolve/main/latest/dict/all/fr/wty-fr-ipa.zip?download=true",
        match_tokens: &["wty-fr-ipa", "kty-fr-ipa"],
    },
    DefaultDict {
        id: "wty-es-en",
        title: "Kaikki ES→EN",
        lang: Lang::Es,
        subtitle: "Spanish–English · Wiktionary/Kaikki (CC BY-SA 4.0)",
        url: "https://huggingface.co/datasets/daxida/wty-release/resolve/main/latest/dict/es/en/wty-es-en.zip?download=true",
        match_tokens: &["wty-es-en", "kty-es-en"],
    },
    DefaultDict {
        id: "wty-es-es",
        title: "Kaikki ES→ES",
        lang: Lang::Es,
        subtitle: "Spanish monolingual · Wiktionary/Kaikki (CC BY-SA 4.0)",
        url: "https://huggingface.co/datasets/daxida/wty-release/resolve/main/latest/dict/es/es/wty-es-es.zip?download=true",
        match_tokens: &["wty-es-es", "kty-es-es"],
    },
    DefaultDict {
        id: "wty-es-ipa",
        title: "Kaikki ES IPA",
        lang: Lang::Es,
        subtitle: "Spanish IPA pronunciations · Wiktionary/Kaikki (CC BY-SA 4.0)",
        url: "https://huggingface.co/datasets/daxida/wty-release/resolve/main/latest/dict/all/es/wty-es-ipa.zip?download=true",
        match_tokens: &["wty-es-ipa", "kty-es-ipa"],
    },
    DefaultDict {
        id: "wty-id-en",
        title: "Kaikki ID→EN",
        lang: Lang::Id,
        subtitle: "Indonesian–English · Wiktionary/Kaikki (CC BY-SA 4.0)",
        url: "https://huggingface.co/datasets/daxida/wty-release/resolve/main/latest/dict/id/en/wty-id-en.zip?download=true",
        match_tokens: &["wty-id-en", "kty-id-en"],
    },
    DefaultDict {
        id: "wty-id-id",
        title: "Kaikki ID→ID",
        lang: Lang::Id,
        subtitle: "Indonesian monolingual · Wiktionary/Kaikki (CC BY-SA 4.0)",
        url: "https://huggingface.co/datasets/daxida/wty-release/resolve/main/latest/dict/id/id/wty-id-id.zip?download=true",
        match_tokens: &["wty-id-id", "kty-id-id"],
    },
    DefaultDict {
        id: "wty-id-ipa",
        title: "Kaikki ID IPA",
        lang: Lang::Id,
        subtitle: "Indonesian IPA pronunciations · Wiktionary/Kaikki (CC BY-SA 4.0)",
        url: "https://huggingface.co/datasets/daxida/wty-release/resolve/main/latest/dict/all/id/wty-id-ipa.zip?download=true",
        match_tokens: &["wty-id-ipa", "kty-id-ipa"],
    },
];

pub const DEFAULT_ZH: (&str, &str) = (ALL[0].title, ALL[0].url);
pub const KO_DEFAULTS: [(&str, &str); 2] = [(ALL[1].title, ALL[1].url), (ALL[2].title, ALL[2].url)];
pub const JA_DEFAULTS: [(&str, &str); 1] = [(ALL[3].title, ALL[3].url)];
pub const EN_DEFAULTS: [(&str, &str); 2] = [(ALL[4].title, ALL[4].url), (ALL[5].title, ALL[5].url)];
pub const DE_DEFAULTS: [(&str, &str); 3] = [
    (ALL[6].title, ALL[6].url),
    (ALL[7].title, ALL[7].url),
    (ALL[8].title, ALL[8].url),
];
pub const FR_DEFAULTS: [(&str, &str); 3] = [
    (ALL[9].title, ALL[9].url),
    (ALL[10].title, ALL[10].url),
    (ALL[11].title, ALL[11].url),
];
pub const ES_DEFAULTS: [(&str, &str); 3] = [
    (ALL[12].title, ALL[12].url),
    (ALL[13].title, ALL[13].url),
    (ALL[14].title, ALL[14].url),
];
pub const ID_DEFAULTS: [(&str, &str); 3] = [
    (ALL[15].title, ALL[15].url),
    (ALL[16].title, ALL[16].url),
    (ALL[17].title, ALL[17].url),
];

pub fn for_lang(lang: Lang) -> &'static [(&'static str, &'static str)] {
    match lang {
        Lang::Zh => std::slice::from_ref(&DEFAULT_ZH),
        Lang::Ko => &KO_DEFAULTS,
        Lang::Ja => &JA_DEFAULTS,
        Lang::En => &EN_DEFAULTS,
        Lang::De => &DE_DEFAULTS,
        Lang::Fr => &FR_DEFAULTS,
        Lang::Es => &ES_DEFAULTS,
        Lang::Id => &ID_DEFAULTS,
    }
}
