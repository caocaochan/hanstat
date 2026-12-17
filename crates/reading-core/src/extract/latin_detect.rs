//! Fast, zero-dependency language identification for Latin-script books
//! (English, German, French, Spanish), with a guard against unsupported Latin
//! languages (Italian, Portuguese, Dutch) so they are not misclassified.

use crate::lang::Lang;
use unicode_segmentation::UnicodeSegmentation;

/// High-frequency closed-class function words distinctive of English.
const EN_WORDS: &[&str] = &[
    "the",
    "of",
    "and",
    "to",
    "a",
    "in",
    "that",
    "is",
    "was",
    "for",
    "it",
    "with",
    "as",
    "his",
    "on",
    "be",
    "at",
    "by",
    "this",
    "had",
    "not",
    "are",
    "but",
    "from",
    "or",
    "have",
    "an",
    "they",
    "which",
    "one",
    "you",
    "were",
    "her",
    "all",
    "she",
    "there",
    "would",
    "their",
    "we",
    "him",
    "been",
    "has",
    "when",
    "who",
    "will",
    "no",
    "if",
    "out",
    "so",
    "what",
    "up",
    "its",
    "about",
    "into",
    "than",
    "them",
    "can",
    "only",
    "other",
    "could",
    "should",
    "must",
    "may",
    "our",
    "my",
    "your",
    "did",
    "does",
    "after",
    "before",
    "because",
    "through",
    "where",
    "while",
    "again",
    "never",
    "always",
    "without",
    "between",
    "against",
    "during",
    "though",
    "himself",
    "herself",
    "themselves",
    "something",
    "nothing",
    "everything",
    "however",
];

/// High-frequency closed-class function words distinctive of German.
const DE_WORDS: &[&str] = &[
    "der", "die", "das", "und", "nicht", "ich", "sie", "ein", "eine", "einen", "einem", "einer",
    "eines", "dem", "den", "des", "ist", "sind", "war", "waren", "haben", "hatte", "hatten",
    "wird", "werden", "wurde", "wurden", "mit", "auf", "für", "von", "vom", "aus", "bei", "beim",
    "nach", "über", "unter", "durch", "aber", "oder", "auch", "noch", "schon", "wenn", "weil",
    "dass", "daß", "sich", "sein", "seine", "seinem", "seinen", "seiner", "ihre", "ihrem", "ihren",
    "mein", "meine", "wir", "ihr", "doch", "nur", "sehr", "mehr", "wieder", "immer", "kann",
    "konnte", "muss", "muß", "musste", "soll", "sollte", "wollte", "zwischen", "ohne", "gegen",
    "zu", "zum", "zur", "im", "am", "ins", "als", "wie", "es", "er",
];

/// High-frequency closed-class function words distinctive of French.
const FR_WORDS: &[&str] = &[
    "le", "la", "les", "des", "un", "une", "dans", "pour", "pas", "que", "qui", "sur", "avec",
    "est", "sont", "était", "étaient", "mais", "plus", "tout", "tous", "toute", "toutes", "comme",
    "cette", "ces", "ses", "son", "sa", "leur", "leurs", "nous", "vous", "ils", "elles", "elle",
    "lui", "moi", "toi", "sans", "sous", "entre", "vers", "chez", "très", "bien", "aussi",
    "encore", "toujours", "jamais", "rien", "autre", "autres", "même", "après", "avant", "donc",
    "alors", "parce", "quand", "fait", "être", "avoir", "peut", "avait", "avaient", "aura", "sera",
    "aux", "du", "au", "ce", "ne", "se", "je", "tu", "il", "on", "où", "ça", "été", "mon", "ma",
    "mes", "ton", "ta", "tes", "notre", "votre", "nos", "vos", "et", "ou", "en",
];

/// High-frequency closed-class function words distinctive of Spanish.
const ES_WORDS: &[&str] = &[
    "el", "la", "los", "las", "un", "una", "unos", "unas", "de", "del", "al", "en", "y", "e", "o",
    "u", "que", "qué", "pero", "sino", "como", "cómo", "más", "menos", "para", "por", "con", "sin",
    "sobre", "entre", "desde", "hacia", "hasta", "según", "contra", "durante", "mediante", "es",
    "son", "era", "eran", "fue", "fueron", "ser", "está", "están", "estaba", "estaban", "estuvo",
    "estar", "hay", "había", "habían", "hubo", "haber", "ha", "han", "he", "hemos", "tiene",
    "tienen", "tenía", "tenían", "tuvo", "tener", "puede", "pueden", "podía", "hace", "hacía",
    "hizo", "hacer", "dijo", "decía", "también", "tampoco", "cuando", "cuándo", "porque", "porqué",
    "aunque", "mientras", "donde", "dónde", "quien", "quién", "cuyo", "cuya", "cuyos", "cuyas",
    "todo", "toda", "todos", "todas", "otro", "otra", "otros", "otras", "mismo", "misma", "mucho",
    "mucha", "muchos", "muchas", "muy", "poco", "cada", "algún", "alguno", "ningún", "ninguno",
    "este", "esta", "estos", "estas", "esto", "ese", "esa", "esos", "esas", "eso", "aquel",
    "aquella", "aquellos", "aquellas", "yo", "tú", "él", "ella", "nosotros", "vosotros", "ellos",
    "ellas", "usted", "ustedes", "me", "te", "se", "nos", "os", "le", "les", "lo", "mi", "mis",
    "tu", "tus", "su", "sus", "nuestro", "nuestra", "ni", "ya", "aún", "todavía", "siempre",
    "nunca", "jamás", "nada", "nadie", "algo", "alguien", "aquí", "allí", "así", "entonces",
    "después", "antes", "ahora", "luego", "tiempo", "lugar", "nombre", "vida", "día", "días",
];

/// Guard words for common unsupported Western European languages (IT/PT/NL)
/// so books in those languages return `None` instead of guessing EN/DE/FR/ES.
const OTHER_LATIN_WORDS: &[&str] = &[
    // Italian
    "gli", "della", "delle", "degli", "nella", "nelle", "dalla", "dalle", "sono", "anche", "perché",
    "tutto", "tutti", "tutte", "questo", "questa", "questi", "queste", "quello", "quella",
    "quelli", "quelle", "essere", "che", "non", "per", "uno", "suo", "sua", "suoi", "loro",
    "aveva", "avevano", "erano", "stato", "stata", "stati", "fatto", "molto", "sempre", "ancora",
    "dopo", "prima", "dove", "quando", "come", "più", "così", "senza", "sotto", "sopra",
    // Portuguese
    "não", "uma", "umas", "uns", "com", "dos", "das", "pelo", "pela", "pelos", "pelas", "mais",
    "mas", "também", "quando", "muito", "muita", "muitos", "estava", "tinha", "tinham", "foram",
    "isso", "isto", "esse", "essa", "esses", "essas", "este", "esta", "você", "vocês", "eles",
    "elas", "nosso", "nossa", "seu", "sua", "seus", "suas", "num", "numa", "aos", "às", "fazer",
    "disse", "pode", "podia", "ainda", "sempre", "nunca", "depois", "antes", "onde", "então",
    "porque", "porém", "através", "sobre", "entre", // Dutch
    "het", "een", "van", "dat", "niet", "voor", "maar", "zijn", "haar", "naar", "ook", "nog",
    "wel", "geen", "deze", "toen", "waar", "heeft", "werd", "worden", "hebben", "zich", "bij",
    "uit", "met", "op", "aan",
];

/// Identify English, German, French, or Spanish from Latin-script text.
/// Returns `None` if there is not enough Latin text or another Latin language
/// clearly outscores EN, DE, FR, and ES.
pub fn detect_latin_lang(text: &str) -> Option<Lang> {
    let mut en = 0u32;
    let mut de = 0u32;
    let mut fr = 0u32;
    let mut es = 0u32;
    let mut other = 0u32;
    let mut words = 0u32;

    let mut de_chars = 0u32;
    let mut fr_chars = 0u32;
    let mut es_chars = 0u32;
    let mut other_chars = 0u32;

    for ch in text.chars() {
        match ch {
            'ß' | 'ẞ' | 'ä' | 'Ä' | 'ö' | 'Ö' => de_chars += 1,
            'è' | 'È' | 'ê' | 'Ê' | 'à' | 'À' | 'ç' | 'Ç' | 'œ' | 'Œ' | 'ù' | 'Ù' | 'ô' | 'Ô' => {
                fr_chars += 1
            }
            'é' | 'É' => {
                fr_chars += 1;
                es_chars += 1;
            }
            'ñ' | 'Ñ' | '¿' | '¡' => es_chars += 4,
            'á' | 'Á' | 'í' | 'Í' | 'ó' | 'Ó' | 'ú' | 'Ú' => es_chars += 1,
            'ã' | 'Ã' | 'õ' | 'Õ' | 'â' | 'Â' | 'ì' | 'Ì' | 'ò' | 'Ò' => other_chars += 3,
            _ => {}
        }
    }

    for raw in text.unicode_words() {
        if !raw.chars().any(char::is_alphabetic) {
            continue;
        }
        words += 1;
        let lower = raw.to_lowercase();
        let mut parts = lower.split(['\'', '\u{2019}']);
        if let Some(first) = parts.next() {
            if let Some(second) = parts.next() {
                if matches!(first, "l" | "d" | "j" | "n" | "qu" | "s" | "c" | "m" | "t")
                    && !second.is_empty()
                {
                    fr += 3;
                }
                if matches!(second, "t" | "re" | "ve" | "ll" | "m" | "d")
                    && matches!(
                        first,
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
                            | "i"
                            | "you"
                            | "we"
                            | "they"
                            | "he"
                            | "she"
                            | "it"
                    )
                {
                    en += 3;
                }
                score_word(second, &mut en, &mut de, &mut fr, &mut es, &mut other);
            }
            score_word(first, &mut en, &mut de, &mut fr, &mut es, &mut other);
        }
        if words >= 1200 {
            break;
        }
    }

    if words < 4 {
        return None;
    }

    let cap = (words / 5).max(2);
    de += (de_chars / 2).min(cap);
    fr += (fr_chars / 2).min(cap);
    es += (es_chars / 2).min(cap);
    other += other_chars.min(cap * 2);

    let best_target = en.max(de).max(fr).max(es);
    if best_target == 0 {
        return None;
    }
    if other > best_target {
        return None;
    }

    if es >= en && es >= de && es >= fr {
        Some(Lang::Es)
    } else if de >= en && de >= fr {
        Some(Lang::De)
    } else if fr >= en && fr >= de {
        Some(Lang::Fr)
    } else {
        Some(Lang::En)
    }
}

fn score_word(w: &str, en: &mut u32, de: &mut u32, fr: &mut u32, es: &mut u32, other: &mut u32) {
    if EN_WORDS.contains(&w) {
        *en += 2;
    }
    if DE_WORDS.contains(&w) {
        *de += 2;
    }
    if FR_WORDS.contains(&w) {
        *fr += 2;
    }
    if ES_WORDS.contains(&w) {
        *es += 2;
    }
    if OTHER_LATIN_WORDS.contains(&w) {
        *other += 2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_english_german_and_french_reliably() {
        let en = "It is a truth universally acknowledged, that a single man in possession of a good fortune, must be in want of a wife.";
        let de = "Als Gregor Samsa eines Morgens aus unruhigen Träumen erwachte, fand er sich in seinem Bett zu einem ungeheueren Ungeziefer verwandelt.";
        let fr = "Longtemps, je me suis couché de bonne heure. Parfois, à peine ma bougie éteinte, mes yeux se fermaient si vite que je n’avais pas le temps de me dire : « Je m’endors. »";
        assert_eq!(detect_latin_lang(en), Some(Lang::En));
        assert_eq!(detect_latin_lang(de), Some(Lang::De));
        assert_eq!(detect_latin_lang(fr), Some(Lang::Fr));
    }

    #[test]
    fn detects_spanish_and_rejects_portuguese_and_italian() {
        let es = "En un lugar de la Mancha, de cuyo nombre no quiero acordarme, no ha mucho tiempo que vivía un hidalgo de los de lanza en astillero, adarga antigua, rocín flaco y galgo corredor.";
        assert_eq!(detect_latin_lang(es), Some(Lang::Es));
        let pt = "Não havia muito tempo que vivia num lugar pequeno, mas também não sabia o que fazer com todas aquelas coisas que tinha visto pela manhã.";
        assert_eq!(detect_latin_lang(pt), None);
        let it = "Nel mezzo del cammin di nostra vita mi ritrovai per una selva oscura, che la diritta via era smarrita. Tutto questo non era ancora stato detto.";
        assert_eq!(detect_latin_lang(it), None);
    }

    #[test]
    fn handles_german_pre_1996_and_french_ascii() {
        let de_old = "Er wußte nicht, daß er das Buch schon gelesen hatte, und machte das Fenster wieder auf.";
        let fr_ascii =
            "Il n'avait pas encore compris qu'elle etait partie sans rien dire a personne.";
        assert_eq!(detect_latin_lang(de_old), Some(Lang::De));
        assert_eq!(detect_latin_lang(fr_ascii), Some(Lang::Fr));
    }

    #[test]
    fn mistagged_en_epub_with_cjk_body_stays_cjk() {
        let lang = crate::extract::epub::detect_lang(
            ["en"],
            ["<html><body><p>这是一个中文故事的开头，虽然元数据错误地标记成了英文。</p></body></html>"
                .to_owned()],
        );
        assert_eq!(lang, Lang::Zh);
    }

    #[test]
    fn european_epub_tags_and_xhtml_script_detection() {
        let de_lang = crate::extract::epub::detect_lang(
            ["de-CH"],
            ["<html><head><title>Test</title></head><body><p>Er steht früh auf und geht hinaus.</p></body></html>".to_owned()],
        );
        assert_eq!(de_lang, Lang::De);

        let fr_lang = crate::extract::epub::detect_lang(
            ["und"],
            ["<html><head><style>.p { color: red; }</style></head><body><p>Longtemps, je me suis couché de bonne heure. Parfois, à peine ma bougie éteinte, mes yeux se fermaient.</p></body></html>".to_owned()],
        );
        assert_eq!(fr_lang, Lang::Fr);
    }
}
