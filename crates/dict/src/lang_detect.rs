//! Automatic language identification for Yomitan dictionaries whose `index.json`
//! omits (or uses an unrecognized) `sourceLanguage`.
//!
//! Combines script detection on sampled headwords/readings, a lightweight
//! Latin-script vocabulary classifier (`En`, `De`, `Fr`, `Es`), and careful
//! title heuristics (including `SRC-TGT` bilingual pairs like `Vicon_FR-EN`).

use hanstat_reading_core::chars::{is_han, is_kana};
use hanstat_reading_core::hangul::is_hangul;
use hanstat_reading_core::lang::Lang;

/// Maximum number of entries sampled when inferring a dictionary's language.
pub const SAMPLE_LIMIT: usize = 512;

/// Infer a dictionary's language from its title when `sourceLanguage` is omitted.
/// Falls back to `Lang::Zh` when the title carries no language cue.
pub fn infer_lang_from_title(title: &str) -> Lang {
    infer_lang_from_title_opt(title).unwrap_or(Lang::Zh)
}

/// Infer a dictionary's source language from its title, returning `None` when
/// the title gives no clear language cue.
pub fn infer_lang_from_title_opt(title: &str) -> Option<Lang> {
    // 1. Distinctive East Asian scripts in the title itself.
    if title.chars().any(is_hangul) {
        return Some(Lang::Ko);
    }
    if title.chars().any(is_kana) {
        return Some(Lang::Ja);
    }

    let lower = title.to_lowercase();

    // 2. Explicit source-target bilingual pairs (`Vicon_FR-EN`, `wty-fr-en`,
    //    `DE→EN`, `EN-FR`, `French-English`, `KO-EN.KRDICT`). The first
    //    language in the pair is the dictionary's source (headword) language.
    if let Some(lang) = detect_title_pair(title) {
        return Some(lang);
    }

    // 3. Well-known dictionary names and full language names (checked before
    //    short 2-letter codes so e.g. `"Dictionnaire de français"` doesn't trip
    //    on the French preposition `"de"`).
    if lower.contains("krdict")
        || lower.contains("korean")
        || lower.contains("nikl")
        || lower.contains("topik")
        || lower.contains("hangul")
    {
        return Some(Lang::Ko);
    }
    if lower.contains("jmdict")
        || lower.contains("jitendex")
        || lower.contains("kanjidic")
        || lower.contains("japanese")
        || lower.contains("jpdb")
        || lower.contains("bccwj")
        || lower.contains("jlpt")
        || lower.contains("narou")
        || lower.contains("jiten")
        || lower.contains("daijirin")
        || lower.contains("daijisen")
        || lower.contains("kojien")
        || lower.contains("shinmeikai")
        || lower.contains("meikyo")
        || title.contains("日本語")
        || title.contains("国語")
        || title.contains("辞典")
    {
        return Some(Lang::Ja);
    }
    if lower.contains("cedict")
        || lower.contains("moedict")
        || lower.contains("chinese")
        || lower.contains("mandarin")
        || lower.contains("cantonese")
        || lower.contains("zhongwen")
        || lower.contains("tocfl")
        || title.contains("中文")
        || title.contains("汉语")
        || title.contains("漢語")
        || title.contains("词典")
        || title.contains("詞典")
        || title.contains("字典")
    {
        return Some(Lang::Zh);
    }
    if lower.contains("french")
        || lower.contains("français")
        || lower.contains("francais")
        || lower.contains("flelex")
        || lower.contains("lexique")
        || lower.contains("larousse")
        || lower.contains("wiktionnaire")
        || lower.contains("littré")
        || lower.contains("littre")
        || lower.contains("cnrtl")
        || lower.contains("tlfi")
    {
        return Some(Lang::Fr);
    }
    if lower.contains("german")
        || lower.contains("deutsch")
        || lower.contains("duden")
        || lower.contains("dwds")
        || lower.contains("wahrig")
        || lower.contains("langenscheidt")
    {
        return Some(Lang::De);
    }
    if lower.contains("spanish")
        || lower.contains("español")
        || lower.contains("espanol")
        || lower.contains("castellano")
        || lower.contains("drae")
    {
        return Some(Lang::Es);
    }
    if lower.contains("indonesian")
        || lower.contains("bahasa indonesia")
        || lower.contains("kamus besar")
        || lower.contains("kbbi")
    {
        return Some(Lang::Id);
    }
    if lower.contains("english")
        || lower.contains("wordnet")
        || lower.contains("merriam")
        || lower.contains("webster")
        || lower.contains("oxford")
        || lower.contains("cambridge")
        || lower.contains("collins")
        || lower.contains("longman")
    {
        return Some(Lang::En);
    }

    // 4. Standalone short language code tokens (`FR-OpenSub`, `OpenSub_DE`,
    //    `wty-fr-ipa`, `ES_freq`, `HSK`, `DELF`, `DELE`, `EN-OpenSub`).
    let tokens = tokenize_title(title);
    for (i, tok) in tokens.iter().enumerate() {
        let l = tok.text.to_lowercase();
        match l.as_str() {
            "hsk" => return Some(Lang::Zh),
            "delf" | "dalf" => return Some(Lang::Fr),
            "dele" | "siele" | "rae" | "dle" => return Some(Lang::Es),
            "ko" | "kor" | "kr" => return Some(Lang::Ko),
            "ja" | "jp" | "jpn" => return Some(Lang::Ja),
            "zh" | "zho" | "chi" | "cmn" => return Some(Lang::Zh),
            "fr" | "fra" | "fre" => return Some(Lang::Fr),
            "es" | "spa" => return Some(Lang::Es),
            "ind" => return Some(Lang::Id),
            "id" => {
                let is_upper = tok.text.chars().all(|c| c.is_ascii_uppercase());
                let code_sep = tok.prev_sep_is_code() || tok.next_sep_is_code();
                if is_upper || code_sep || i == 0 {
                    return Some(Lang::Id);
                }
            }
            // Guard against lowercase French/Spanish preposition `" de "` in prose titles.
            "de" | "deu" | "ger" => {
                let is_upper = tok.text.chars().all(|c| c.is_ascii_uppercase());
                let code_sep = tok.prev_sep_is_code() || tok.next_sep_is_code();
                if l != "de" || is_upper || code_sep || i == 0 {
                    return Some(Lang::De);
                }
            }
            // Trailing `"EN"` on bilingual dictionaries (`KRDICT EN`, `SomeDict_EN`)
            // usually names the gloss language, not the headword language. Only trust
            // standalone `"en"`/`"eng"` at the start of the title (`EN-OpenSub`, `en_freq`).
            "en" | "eng" if i == 0 => {
                let is_upper = tok.text.chars().all(|c| c.is_ascii_uppercase());
                let code_sep = tok.next_sep_is_code();
                if l != "en" || is_upper || code_sep {
                    return Some(Lang::En);
                }
            }
            _ => {}
        }
    }

    None
}

struct TitleToken<'a> {
    text: &'a str,
    prev_sep: &'a str,
    next_sep: &'a str,
}

impl TitleToken<'_> {
    fn prev_sep_is_code(&self) -> bool {
        self.prev_sep
            .chars()
            .any(|c| matches!(c, '-' | '_' | '/' | '.' | '→' | '–' | '—' | ':'))
    }

    fn next_sep_is_code(&self) -> bool {
        self.next_sep
            .chars()
            .any(|c| matches!(c, '-' | '_' | '/' | '.' | '→' | '–' | '—' | ':'))
    }
}

fn tokenize_title(title: &str) -> Vec<TitleToken<'_>> {
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut start: Option<usize> = None;
    for (idx, ch) in title.char_indices() {
        if ch.is_alphanumeric() {
            if start.is_none() {
                start = Some(idx);
            }
        } else if let Some(s) = start.take() {
            spans.push((s, idx));
        }
    }
    if let Some(s) = start {
        spans.push((s, title.len()));
    }
    let mut out = Vec::with_capacity(spans.len());
    for i in 0..spans.len() {
        let (s, e) = spans[i];
        let prev_end = if i == 0 { 0 } else { spans[i - 1].1 };
        let next_start = if i + 1 < spans.len() {
            spans[i + 1].0
        } else {
            title.len()
        };
        out.push(TitleToken {
            text: &title[s..e],
            prev_sep: &title[prev_end..s],
            next_sep: &title[e..next_start],
        });
    }
    out
}

fn token_to_lang(tok: &str) -> Option<Lang> {
    match tok.to_lowercase().as_str() {
        "zh" | "zho" | "chi" | "cmn" | "chinese" | "mandarin" => Some(Lang::Zh),
        "ko" | "kor" | "kr" | "korean" => Some(Lang::Ko),
        "ja" | "jp" | "jpn" | "japanese" => Some(Lang::Ja),
        "en" | "eng" | "english" | "anglais" | "englisch" | "inglés" | "ingles" => Some(Lang::En),
        "de" | "deu" | "ger" | "german" | "deutsch" | "allemand" | "alemán" | "aleman" => {
            Some(Lang::De)
        }
        "fr" | "fra" | "fre" | "french" | "français" | "francais" | "französisch" | "francés"
        | "frances" => Some(Lang::Fr),
        "es" | "spa" | "spanish" | "español" | "espanol" | "espagnol" | "spanisch" => {
            Some(Lang::Es)
        }
        "id" | "ind" | "indonesian" | "indonesia" | "indonésien" | "indonesisch" => Some(Lang::Id),
        _ => None,
    }
}

fn is_pair_separator(sep: &str) -> bool {
    let trimmed = sep.trim();
    if trimmed.is_empty() {
        return false;
    }
    trimmed
        .chars()
        .all(|c| matches!(c, '-' | '_' | '/' | '→' | '–' | '—' | '>' | ':'))
}

fn detect_title_pair(title: &str) -> Option<Lang> {
    detect_title_pair_langs(title).map(|(src, _)| src)
}

fn detect_title_pair_langs(title: &str) -> Option<(Lang, Lang)> {
    let tokens = tokenize_title(title);
    for i in 0..tokens.len() {
        let Some(src) = token_to_lang(tokens[i].text) else {
            continue;
        };
        // Guard against lowercase `"de"` / `"en"` prepositions unless paired with an explicit pair separator.
        if i + 1 < tokens.len()
            && is_pair_separator(tokens[i].next_sep)
            && let Some(tgt) = token_to_lang(tokens[i + 1].text)
        {
            return Some((src, tgt));
        }
        // `French to English`, `German to English`, etc.
        if i + 2 < tokens.len()
            && tokens[i + 1].text.eq_ignore_ascii_case("to")
            && let Some(tgt) = token_to_lang(tokens[i + 2].text)
        {
            return Some((src, tgt));
        }
    }
    None
}

/// Infer a dictionary's target (definition/gloss) language from its title,
/// e.g. `wty-de-en` / `Kaikki FR→EN` / `CC-CEDICT` / `Jitendex` / `KRDICT EN` → `Some(Lang::En)`,
/// `wty-de-de` → `Some(Lang::De)`. Returns `None` when the title does not name a gloss language.
pub fn infer_target_lang_from_title(title: &str) -> Option<Lang> {
    if let Some((_, tgt)) = detect_title_pair_langs(title) {
        return Some(tgt);
    }
    let lower = title.to_lowercase();
    if lower.contains("cedict")
        || lower.contains("jitendex")
        || lower.contains("jmdict")
        || lower.contains("wordnet")
        || lower.contains("oxford")
        || lower.contains("cambridge")
        || lower.contains("merriam")
    {
        return Some(Lang::En);
    }
    // Trailing `"EN"`/`"ENG"` token on bilingual dicts (`KRDICT EN`, `SomeDict_EN`).
    let tokens = tokenize_title(title);
    if tokens.len() >= 2
        && let Some(last) = tokens.last()
    {
        let lt = last.text.to_lowercase();
        if matches!(lt.as_str(), "en" | "eng" | "english")
            && (lt != "en"
                || last.text.chars().all(|c| c.is_ascii_uppercase())
                || last.prev_sep_is_code())
        {
            return Some(Lang::En);
        }
    }
    None
}

/// Infer a dictionary's language from its title and a sample of `(expr, reading)` pairs.
pub fn guess_lang_from_entries<'a>(
    title: &str,
    entries: impl IntoIterator<Item = (&'a str, &'a str)>,
    has_kanji_bank: bool,
) -> Lang {
    let mut total = 0usize;
    let mut ko_hits = 0usize;
    let mut ja_hits = 0usize;
    let mut han_expr_hits = 0usize;
    let mut latin_exprs: Vec<&'a str> = Vec::new();

    for (expr, reading) in entries.into_iter().take(SAMPLE_LIMIT) {
        total += 1;
        if expr.chars().chain(reading.chars()).any(is_hangul) {
            ko_hits += 1;
        } else if expr.chars().chain(reading.chars()).any(is_kana) {
            ja_hits += 1;
        } else if expr.chars().any(is_han) {
            han_expr_hits += 1;
        } else if expr.chars().any(is_latin_letter) {
            latin_exprs.push(expr);
        }
    }

    let title_hint = infer_lang_from_title_opt(title);

    if total == 0 {
        return if has_kanji_bank {
            Lang::Ja
        } else {
            title_hint.unwrap_or(Lang::Zh)
        };
    }

    if ko_hits > 0 && (ko_hits * 4 >= total || (total < 16 && ko_hits >= 1)) {
        return Lang::Ko;
    }
    if ja_hits > 0 && (ja_hits >= 3 || (total < 16 && ja_hits >= 1)) {
        return Lang::Ja;
    }

    if han_expr_hits > 0 && han_expr_hits >= latin_exprs.len() {
        return match title_hint {
            Some(Lang::Ja) => Lang::Ja,
            _ => Lang::Zh,
        };
    }

    if !latin_exprs.is_empty() {
        return classify_latin_dict(&latin_exprs, title_hint);
    }

    title_hint.unwrap_or(Lang::Zh)
}

fn is_latin_letter(c: char) -> bool {
    c.is_ascii_alphabetic() || matches!(c, '\u{00C0}'..='\u{024F}' | '\u{1E00}'..='\u{1EFF}')
}

/// Classify a Latin-script dictionary (`En`, `De`, `Fr`, `Es`, `Id`) from sampled headwords
/// and an optional title hint. Designed for vocabulary/lemma lists (where function
/// words are sparse and diacritics, capitalization, suffixes, and digraphs carry the signal).
fn classify_latin_dict(exprs: &[&str], title_hint: Option<Lang>) -> Lang {
    let mut en = 0u32;
    let mut de = 0u32;
    let mut fr = 0u32;
    let mut es = 0u32;
    let mut id = 0u32;

    let mut diacritic_words = 0u32;
    let mut titlecase_words = 0u32;
    let mut word_count = 0u32;

    for &expr in exprs {
        let trimmed = expr.trim();
        if trimmed.is_empty() {
            continue;
        }
        word_count += 1;

        let mut has_diacritic = false;
        for ch in trimmed.chars() {
            match ch {
                'ß' | 'ẞ' => {
                    de += 12;
                    has_diacritic = true;
                }
                'ä' | 'Ä' | 'ö' | 'Ö' => {
                    de += 6;
                    has_diacritic = true;
                }
                'ü' | 'Ü' => {
                    de += 3;
                    es += 1;
                    has_diacritic = true;
                }
                'ç' | 'Ç' | 'œ' | 'Œ' | 'è' | 'È' | 'ê' | 'Ê' | 'à' | 'À' | 'ù' | 'Ù' | 'ô'
                | 'Ô' | 'î' | 'Î' | 'â' | 'Â' | 'û' | 'Û' | 'ë' | 'Ë' | 'ï' | 'Ï' => {
                    fr += 6;
                    has_diacritic = true;
                }
                'é' | 'É' => {
                    fr += 3;
                    es += 2;
                    has_diacritic = true;
                }
                'ñ' | 'Ñ' | '¿' | '¡' => {
                    es += 12;
                    has_diacritic = true;
                }
                'á' | 'Á' | 'í' | 'Í' | 'ó' | 'Ó' | 'ú' | 'Ú' => {
                    es += 6;
                    has_diacritic = true;
                }
                _ => {}
            }
        }
        if has_diacritic {
            diacritic_words += 1;
        }

        // German nouns are capitalized (first char uppercase, second char lowercase).
        let mut chars = trimmed.chars();
        if let (Some(c0), Some(c1)) = (chars.next(), chars.next())
            && c0.is_uppercase()
            && c1.is_lowercase()
            && !trimmed.contains(' ')
        {
            titlecase_words += 1;
        }

        let lower = trimmed.to_lowercase();

        // French elisions (`l'homme`, `d'accord`, `s'il`, `aujourd'hui`).
        if let Some((prefix, rest)) = lower.split_once(['\'', '\u{2019}'])
            && !rest.is_empty()
        {
            if matches!(
                prefix,
                "l" | "d" | "s" | "j" | "n" | "c" | "qu" | "jusqu" | "presqu" | "aujourd"
            ) {
                fr += 8;
            } else if matches!(rest, "t" | "re" | "ve" | "ll" | "s")
                && matches!(
                    prefix,
                    "don"
                        | "doesn"
                        | "didn"
                        | "won"
                        | "can"
                        | "isn"
                        | "aren"
                        | "wasn"
                        | "weren"
                        | "haven"
                        | "hasn"
                        | "hadn"
                        | "wouldn"
                        | "couldn"
                        | "shouldn"
                        | "it"
                        | "that"
                        | "what"
                        | "there"
                        | "here"
                        | "let"
                )
            {
                en += 6;
            }
        }

        // Score individual word tokens inside the headword.
        for tok in lower
            .split(|c: char| !c.is_alphabetic())
            .filter(|t| t.chars().count() >= 2)
        {
            score_function_word(tok, &mut en, &mut de, &mut fr, &mut es, &mut id);
            score_orthography(tok, &mut en, &mut de, &mut fr, &mut es, &mut id);
        }
    }

    // German noun capitalization rate (~35–60% in German dicts vs <10% in EN/FR/ES/ID).
    if word_count >= 20 && titlecase_words * 4 >= word_count {
        de += titlecase_words * 2;
    }

    // Pure-ASCII vocabulary favors English/Indonesian over DE/FR/ES.
    if word_count >= 20 && diacritic_words * 50 < word_count {
        if id > en {
            id += word_count;
        } else {
            en += word_count;
        }
    }

    let scores = [
        (Lang::En, en),
        (Lang::De, de),
        (Lang::Fr, fr),
        (Lang::Es, es),
        (Lang::Id, id),
    ];
    let (best_lang, best_score) = scores
        .into_iter()
        .max_by_key(|&(_, s)| s)
        .unwrap_or((Lang::En, 0));
    let second_score = scores
        .into_iter()
        .filter(|&(l, _)| l != best_lang)
        .map(|(_, s)| s)
        .max()
        .unwrap_or(0);

    // Explicit Latin title hint (`Vicon_FR-EN`, `FR-OpenSub`, `DE-OpenSub`, `FleLex_B`)
    // wins unless headwords overwhelmingly prove a different language.
    if let Some(hint) = title_hint.filter(|l| l.is_latin()) {
        if hint == best_lang {
            return hint;
        }
        let hint_score = scores
            .into_iter()
            .find(|&(l, _)| l == hint)
            .map_or(0, |(_, s)| s);
        if best_score < 20 || best_score <= hint_score.saturating_mul(3) {
            return hint;
        }
    }

    if best_score == 0 || (best_score == second_score && title_hint.is_none()) {
        return title_hint.filter(|l| l.is_latin()).unwrap_or(Lang::En);
    }

    best_lang
}

fn score_function_word(
    w: &str,
    en: &mut u32,
    de: &mut u32,
    fr: &mut u32,
    es: &mut u32,
    id: &mut u32,
) {
    const EN: &[&str] = &[
        "the", "and", "that", "with", "this", "from", "they", "which", "would", "there", "their",
        "about", "into", "through", "where", "while", "because", "between", "against", "without",
        "should", "could", "have", "been", "were", "what", "when", "your", "only", "other",
    ];
    const DE: &[&str] = &[
        "der", "die", "das", "und", "nicht", "ich", "ein", "eine", "einen", "einem", "einer",
        "dem", "den", "des", "ist", "sind", "war", "haben", "wird", "werden", "wurde", "mit",
        "auf", "für", "von", "aus", "bei", "nach", "über", "unter", "durch", "aber", "oder",
        "auch", "noch", "schon", "wenn", "weil", "dass", "sich", "sein", "wir", "doch", "sehr",
        "mehr", "wieder", "immer", "kann", "muss", "zwischen", "ohne", "gegen",
    ];
    const FR: &[&str] = &[
        "les", "des", "une", "dans", "pour", "pas", "que", "qui", "sur", "avec", "sont", "était",
        "mais", "plus", "tout", "tous", "toute", "comme", "cette", "ces", "ses", "leur", "leurs",
        "nous", "vous", "ils", "elles", "elle", "lui", "moi", "toi", "sans", "sous", "chez",
        "très", "bien", "aussi", "encore", "toujours", "jamais", "rien", "autre", "même", "après",
        "avant", "donc", "alors", "parce", "quand", "être", "avoir", "peut", "aux", "été", "où",
    ];
    const ES: &[&str] = &[
        "los", "las", "una", "unos", "unas", "del", "pero", "sino", "como", "más", "menos", "para",
        "por", "sin", "sobre", "desde", "hacia", "hasta", "según", "contra", "durante", "está",
        "están", "estaba", "estar", "había", "haber", "tiene", "tienen", "tener", "puede", "hacer",
        "también", "tampoco", "cuando", "porque", "aunque", "mientras", "donde", "quien", "todo",
        "toda", "todos", "otro", "otra", "mismo", "mucho", "muy", "poco", "cada", "este", "esta",
        "estos", "nosotros", "ellos", "ellas", "usted", "siempre", "nunca", "nada", "nadie",
        "algo", "aquí", "allí", "después", "antes", "ahora", "luego",
    ];

    const ID: &[&str] = &[
        "yang",
        "dan",
        "dari",
        "untuk",
        "dengan",
        "pada",
        "dalam",
        "tidak",
        "adalah",
        "akan",
        "juga",
        "atau",
        "sudah",
        "saya",
        "kamu",
        "mereka",
        "kami",
        "kita",
        "bisa",
        "dapat",
        "oleh",
        "sebagai",
        "karena",
        "tetapi",
        "namun",
        "bahwa",
        "jika",
        "kalau",
        "ketika",
        "seperti",
        "hanya",
        "saja",
        "masih",
        "belum",
        "sedang",
        "telah",
        "harus",
        "sangat",
        "lebih",
        "paling",
        "semua",
        "setiap",
        "beberapa",
        "siapa",
        "bagaimana",
        "mengapa",
        "setelah",
        "sebelum",
        "hingga",
        "sampai",
        "tanpa",
        "tentang",
        "terhadap",
        "bukan",
        "jangan",
        "sendiri",
        "sebuah",
        "banyak",
        "orang",
        "rumah",
        "waktu",
        "tahun",
        "hari",
    ];

    if EN.contains(&w) {
        *en += 6;
    }
    if DE.contains(&w) {
        *de += 6;
    }
    if FR.contains(&w) {
        *fr += 6;
    }
    if ES.contains(&w) {
        *es += 6;
    }
    if ID.contains(&w) {
        *id += 6;
    }
}

fn score_orthography(
    w: &str,
    en: &mut u32,
    de: &mut u32,
    fr: &mut u32,
    es: &mut u32,
    id: &mut u32,
) {
    let char_len = w.chars().count();
    if char_len < 3 {
        return;
    }

    // High-signal German patterns
    if w.contains("sch") {
        *de += 4;
    }
    if w.contains("tz") || w.contains("pf") {
        *de += 3;
    }
    if w.ends_with("keit") || w.ends_with("heit") || w.ends_with("schaft") || w.ends_with("ieren") {
        *de += 6;
    } else if w.ends_with("lich") || w.ends_with("ung") || w.ends_with("lein") {
        *de += 4;
    } else if char_len >= 5 && (w.ends_with("chen") || w.ends_with("isch")) {
        *de += 3;
    }

    // High-signal French patterns
    if w.ends_with("eaux") || w.ends_with("euse") || w.ends_with("aient") || w.ends_with("ouille") {
        *fr += 6;
    } else if w.ends_with("eau")
        || w.ends_with("eux")
        || w.ends_with("oir")
        || w.ends_with("oire")
        || w.ends_with("aille")
        || w.ends_with("iser")
        || w.ends_with("ifier")
        || w.ends_with("ement")
    {
        *fr += 4;
    } else if w.ends_with("ique")
        || w.ends_with("eur")
        || w.ends_with("aine")
        || w.ends_with("ette")
        || w.ends_with("ille")
        || w.ends_with("ois")
        || w.ends_with("aux")
    {
        *fr += 3;
    }

    // High-signal Spanish patterns
    if w.ends_with("ción")
        || w.ends_with("sión")
        || w.ends_with("miento")
        || w.ends_with("izar")
        || w.ends_with("ificar")
    {
        *es += 6;
    } else if w.ends_with("dad")
        || w.ends_with("tad")
        || w.ends_with("anza")
        || w.ends_with("encia")
        || w.ends_with("ancia")
        || w.ends_with("mente")
        || w.ends_with("illo")
        || w.ends_with("illa")
        || w.ends_with("eza")
        || w.ends_with("dora")
    {
        *es += 4;
    } else if char_len >= 5
        && (w.ends_with("ado")
            || w.ends_with("ada")
            || w.ends_with("oso")
            || w.ends_with("osa")
            || w.ends_with("aje")
            || w.ends_with("ero")
            || w.ends_with("dor"))
    {
        *es += 3;
    }

    // High-signal English patterns
    if w.contains("igh") || w.ends_with("ould") || w.ends_with("ough") || w.ends_with("ght") {
        *en += 5;
    }
    if w.contains("wh") || w.contains("kn") || w.contains("wr") {
        *en += 4;
    }
    if w.contains("th") {
        *en += 3;
    }
    if w.contains("sh") || w.contains("ck") {
        *en += 2;
    }
    if w.ends_with("ness")
        || w.ends_with("ful")
        || w.ends_with("less")
        || w.ends_with("ship")
        || w.ends_with("hood")
    {
        *en += 5;
    } else if char_len >= 5 && w.ends_with("ing") {
        *en += 4;
    } else if char_len >= 5 && (w.ends_with("ish") || w.ends_with("ize") || w.ends_with("ify")) {
        *en += 3;
    }

    // High-signal Indonesian patterns (digraphs `ng`/`ny`/`sy`/`kh`, `meN-/peN-/ber-/ter-`, `-kan`/`-nya`)
    if w.contains("ng") && !w.ends_with("ing") && !w.ends_with("ung") {
        *id += 3;
    }
    if w.contains("ny") || w.contains("sy") {
        *id += 4;
    }
    if char_len >= 5
        && (w.starts_with("meng")
            || w.starts_with("meny")
            || w.starts_with("memb")
            || w.starts_with("peng")
            || w.starts_with("peny")
            || w.starts_with("pemb")
            || w.starts_with("diper")
            || w.starts_with("memper"))
    {
        *id += 6;
    } else if char_len >= 6
        && (w.starts_with("ber") || w.starts_with("ter") || w.starts_with("ke"))
        && (w.ends_with("kan") || w.ends_with("an") || w.ends_with("nya"))
    {
        *id += 5;
    }
    if char_len >= 5 && (w.ends_with("kan") || w.ends_with("nya")) {
        *id += 4;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_pairs_pick_source_language() {
        assert_eq!(infer_lang_from_title_opt("Vicon_FR-EN"), Some(Lang::Fr));
        assert_eq!(infer_lang_from_title_opt("wty-fr-en"), Some(Lang::Fr));
        assert_eq!(infer_lang_from_title_opt("EN-FR"), Some(Lang::En));
        assert_eq!(infer_lang_from_title_opt("DE-EN"), Some(Lang::De));
        assert_eq!(infer_lang_from_title_opt("EN-DE"), Some(Lang::En));
        assert_eq!(infer_lang_from_title_opt("ES→EN"), Some(Lang::Es));
        assert_eq!(infer_lang_from_title_opt("KO-EN.KRDICT"), Some(Lang::Ko));
        assert_eq!(infer_lang_from_title_opt("French-English"), Some(Lang::Fr));
        assert_eq!(
            infer_lang_from_title_opt("German to English"),
            Some(Lang::De)
        );
    }

    #[test]
    fn title_single_tokens_and_preposition_guards() {
        assert_eq!(infer_lang_from_title_opt("FR-OpenSub"), Some(Lang::Fr));
        assert_eq!(infer_lang_from_title_opt("FleLex_B"), Some(Lang::Fr));
        assert_eq!(infer_lang_from_title_opt("DE-OpenSub"), Some(Lang::De));
        assert_eq!(infer_lang_from_title_opt("ES-OpenSub"), Some(Lang::Es));
        assert_eq!(infer_lang_from_title_opt("EN-OpenSub"), Some(Lang::En));
        assert_eq!(infer_lang_from_title_opt("KRDICT EN"), Some(Lang::Ko));
        assert_eq!(infer_lang_from_title_opt("CC-CEDICT"), Some(Lang::Zh));
        assert_eq!(infer_lang_from_title_opt("Jitendex"), Some(Lang::Ja));
        // Lowercase French/Spanish preposition `"de"` must not trigger German!
        assert_eq!(infer_lang_from_title_opt("Vocabulaire de base"), None);
        assert_eq!(
            infer_lang_from_title_opt("Dictionnaire de français"),
            Some(Lang::Fr)
        );
        assert_eq!(
            infer_lang_from_title_opt("Diccionario de español"),
            Some(Lang::Es)
        );
        // Trailing `"EN"` on an unknown title should stay None so content decides.
        assert_eq!(infer_lang_from_title_opt("MyCustomDict EN"), None);
    }

    #[test]
    fn classifies_french_lemmas_even_without_title_hint() {
        let fr_lemmas = [
            ("maison", ""),
            ("être", ""),
            ("château", ""),
            ("garçon", ""),
            ("fenêtre", ""),
            ("événement", ""),
            ("bibliothèque", ""),
            ("préférer", ""),
            ("aujourd'hui", ""),
            ("l'homme", ""),
            ("d'accord", ""),
            ("bientôt", ""),
            ("déjà", ""),
            ("français", ""),
            ("cœur", ""),
            ("où", ""),
            ("chanteuse", ""),
            ("pouvoir", ""),
            ("oiseaux", ""),
            ("merveilleux", ""),
            ("rapidement", ""),
            ("politique", ""),
            ("travailler", ""),
            ("boulangerie", ""),
        ];
        assert_eq!(
            guess_lang_from_entries("OpaqueFreqList", fr_lemmas, false),
            Lang::Fr
        );
    }

    #[test]
    fn classifies_german_lemmas_even_without_title_hint() {
        let de_lemmas = [
            ("Haus", ""),
            ("Straße", ""),
            ("Bücher", ""),
            ("Möglichkeit", ""),
            ("Freundschaft", ""),
            ("Wohnung", ""),
            ("Schule", ""),
            ("Mädchen", ""),
            ("Übung", ""),
            ("Größe", ""),
            ("Verantwortung", ""),
            ("Gesundheit", ""),
            ("sprechen", ""),
            ("verstehen", ""),
            ("studieren", ""),
            ("freundlich", ""),
            ("Plötzlich", ""),
            ("Apfel", ""),
            ("Krankenhaus", ""),
            ("Zug", ""),
            ("Wetter", ""),
            ("Zeit", ""),
        ];
        assert_eq!(
            guess_lang_from_entries("OpaqueDict", de_lemmas, false),
            Lang::De
        );
    }

    #[test]
    fn classifies_spanish_lemmas_even_without_title_hint() {
        let es_lemmas = [
            ("canción", ""),
            ("niño", ""),
            ("español", ""),
            ("corazón", ""),
            ("ciudad", ""),
            ("libertad", ""),
            ("pensamiento", ""),
            ("rápidamente", ""),
            ("hermoso", ""),
            ("trabajar", ""),
            ("difícil", ""),
            ("teléfono", ""),
            ("música", ""),
            ("mañana", ""),
            ("año", ""),
            ("habitación", ""),
            ("esperanza", ""),
            ("paciencia", ""),
            ("cansado", ""),
            ("amarillo", ""),
            ("fácil", ""),
            ("árbol", ""),
        ];
        assert_eq!(
            guess_lang_from_entries("OpaqueDict", es_lemmas, false),
            Lang::Es
        );
    }

    #[test]
    fn classifies_english_lemmas_even_without_title_hint() {
        let en_lemmas = [
            ("thinking", ""),
            ("happiness", ""),
            ("wonderful", ""),
            ("thought", ""),
            ("through", ""),
            ("without", ""),
            ("between", ""),
            ("knowledge", ""),
            ("writing", ""),
            ("wherever", ""),
            ("friendship", ""),
            ("childhood", ""),
            ("careless", ""),
            ("bright", ""),
            ("weather", ""),
            ("shadow", ""),
            ("clock", ""),
            ("quickly", ""),
            ("running", ""),
            ("building", ""),
            ("another", ""),
            ("something", ""),
        ];
        assert_eq!(
            guess_lang_from_entries("OpaqueDict", en_lemmas, false),
            Lang::En
        );
    }

    #[test]
    fn classifies_indonesian_lemmas_even_without_title_hint() {
        let id_lemmas = [
            ("membaca", ""),
            ("menulis", ""),
            ("berjalan", ""),
            ("pekerjaan", ""),
            ("pengetahuan", ""),
            ("kehidupan", ""),
            ("masyarakat", ""),
            ("pemerintah", ""),
            ("menggunakan", ""),
            ("menyampaikan", ""),
            ("perjalanan", ""),
            ("kebudayaan", ""),
            ("perpustakaan", ""),
            ("bagaimana", ""),
            ("sekarang", ""),
            ("bersama", ""),
            ("kembali", ""),
            ("menjadi", ""),
            ("terjadi", ""),
            ("sebuah", ""),
            ("banyak", ""),
            ("dengan", ""),
        ];
        assert_eq!(
            guess_lang_from_entries("OpaqueDict", id_lemmas, false),
            Lang::Id
        );
        assert_eq!(infer_lang_from_title_opt("wty-id-en"), Some(Lang::Id));
        assert_eq!(infer_lang_from_title_opt("wty-id-id"), Some(Lang::Id));
        assert_eq!(infer_lang_from_title_opt("wty-id-ipa"), Some(Lang::Id));
        assert_eq!(infer_target_lang_from_title("wty-id-en"), Some(Lang::En));
        assert_eq!(infer_target_lang_from_title("wty-id-id"), Some(Lang::Id));
    }

    #[test]
    fn chinese_with_pinyin_readings_stays_chinese() {
        let zh_entries = [
            ("中国", "zhōng guó"),
            ("学习", "xué xí"),
            ("朋友", "péng you"),
            ("天气", "tiān qì"),
            ("工作", "gōng zuò"),
            ("生活", "shēng huó"),
        ];
        assert_eq!(
            guess_lang_from_entries("MyDict EN", zh_entries, false),
            Lang::Zh
        );
    }

    #[test]
    fn infers_target_gloss_language_from_bilingual_and_monolingual_titles() {
        assert_eq!(infer_target_lang_from_title("wty-de-en"), Some(Lang::En));
        assert_eq!(infer_target_lang_from_title("wty-de-de"), Some(Lang::De));
        assert_eq!(infer_target_lang_from_title("Kaikki FR→EN"), Some(Lang::En));
        assert_eq!(infer_target_lang_from_title("Kaikki ES→ES"), Some(Lang::Es));
        assert_eq!(infer_target_lang_from_title("Vicon_FR-EN"), Some(Lang::En));
        assert_eq!(infer_target_lang_from_title("KO-EN.KRDICT"), Some(Lang::En));
        assert_eq!(infer_target_lang_from_title("KRDICT EN"), Some(Lang::En));
        assert_eq!(
            infer_target_lang_from_title("CC-CEDICT [2026-12-11]"),
            Some(Lang::En)
        );
        assert_eq!(
            infer_target_lang_from_title("Jitendex.org [2026-11-23]"),
            Some(Lang::En)
        );
        assert_eq!(
            infer_target_lang_from_title("German to French"),
            Some(Lang::Fr)
        );
        assert_eq!(infer_target_lang_from_title("现代汉语词典"), None);
    }
}
