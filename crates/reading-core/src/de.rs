//! Clean-room German morphological deinflector: regular & strong verbs,
//! separable/inseparable prefix projection, `-ge-`/`-zu-` infixes, participial
//! adjectives, noun plurals with umlaut reversal, adjective comparisons,
//! preposition-article contractions, and `ß`↔`ss` fallback.
//!
//! Written from public reference grammars (`docs/european-deinflection-spec.md`).

use crate::eu_morph::{Candidate, capitalize_first, dedup_candidates, normalize_apostrophes, pos};
use std::collections::HashMap;
use std::sync::OnceLock;

/// Inseparable German verbal prefixes (never take `-ge-`, never split in main clauses).
pub const INSEPARABLE_PREFIXES: &[&str] = &[
    "hinter", "wider", "miss", "emp", "ent", "ver", "zer", "be", "er", "ge",
];

/// Productive German separable prefixes (ordered longest-first for greedy matching).
pub const SEPARABLE_PREFIXES: &[&str] = &[
    "durcheinander",
    "auseinander",
    "übereinander",
    "gegenüber",
    "unterwegs",
    "zusammen",
    "entgegen",
    "herunter",
    "hinunter",
    "zugrunde",
    "zustande",
    "zwischen",
    "überein",
    "entlang",
    "herüber",
    "hinüber",
    "schwarz",
    "trocken",
    "vorüber",
    "zurecht",
    "zuwider",
    "daneben",
    "darüber",
    "darunter",
    "dagegen",
    "wieder",
    "weiter",
    "zurück",
    "herauf",
    "heraus",
    "herein",
    "herbei",
    "hervor",
    "hinauf",
    "hinaus",
    "hinein",
    "hinweg",
    "nieder",
    "schief",
    "sicher",
    "voraus",
    "vorbei",
    "vorher",
    "vorweg",
    "aufrecht",
    "zurecht",
    "auseinander",
    "gegenüber",
    "bekannt",
    "kaputt",
    "frei",
    "hoch",
    "tief",
    "nahe",
    "nah",
    "tot",
    "voll",
    "wach",
    "wohl",
    "klar",
    "kurz",
    "darauf",
    "daraus",
    "gleich",
    "sondern",
    "zutage",
    "zuteil",
    "durch",
    "empor",
    "gegen",
    "herab",
    "heran",
    "herum",
    "hinab",
    "hinan",
    "hinzu",
    "krank",
    "preis",
    "recht",
    "statt",
    "still",
    "unter",
    "voran",
    "zuvor",
    "dabei",
    "dafür",
    "daher",
    "dahin",
    "daran",
    "darin",
    "darum",
    "davon",
    "davor",
    "über",
    "fehl",
    "fern",
    "fest",
    "fort",
    "frei",
    "heim",
    "hoch",
    "inne",
    "klar",
    "kurz",
    "lang",
    "lieb",
    "nach",
    "nahe",
    "rück",
    "satt",
    "teil",
    "voll",
    "wach",
    "wahr",
    "warm",
    "wohl",
    "dazu",
    "auf",
    "aus",
    "bei",
    "dar",
    "ein",
    "her",
    "hin",
    "los",
    "mit",
    "tot",
    "vor",
    "weg",
    "ab",
    "an",
    "da",
    "um",
    "zu",
];

/// Dual-use prefixes (can be separable OR inseparable depending on verb/meaning).
pub const DUAL_PREFIXES: &[&str] = &["durch", "über", "unter", "um", "wieder", "wider", "hinter"];

/// Check whether `tok` (lowercase) is a recognized German separable prefix particle.
pub fn is_separable_prefix(tok: &str) -> bool {
    // Exclude "sondern" which is a conjunction, not a standalone particle.
    tok != "sondern" && SEPARABLE_PREFIXES.contains(&tok)
}

/// Preposition-article contractions: `(surface, preposition_lemma)`.
const PREP_CONTRACTIONS: &[(&str, &str)] = &[
    ("im", "in"),
    ("am", "an"),
    ("zum", "zu"),
    ("zur", "zu"),
    ("vom", "von"),
    ("beim", "bei"),
    ("ins", "in"),
    ("ans", "an"),
    ("aufs", "auf"),
    ("durchs", "durch"),
    ("fürs", "für"),
    ("ums", "um"),
    ("unterm", "unter"),
    ("unters", "unter"),
    ("untern", "unter"),
    ("überm", "über"),
    ("übers", "über"),
    ("übern", "über"),
    ("hinterm", "hinter"),
    ("hinters", "hinter"),
    ("hintern", "hinter"),
    ("vorm", "vor"),
    ("vors", "vor"),
];

/// Irregular German adjectives & adverbs: `(surface, lemma)`.
const IRREGULAR_ADJ: &[(&str, &str)] = &[
    ("besser", "gut"),
    ("best", "gut"),
    ("mehr", "viel"),
    ("meist", "viel"),
    ("höher", "hoch"),
    ("höchst", "hoch"),
    ("hoh", "hoch"),
    ("näher", "nah"),
    ("nächst", "nah"),
    ("lieber", "gern"),
    ("liebst", "gern"),
    ("eher", "bald"),
    ("ehest", "bald"),
    ("minder", "wenig"),
    ("mindest", "wenig"),
    ("größer", "groß"),
    ("größt", "groß"),
    ("grösser", "groß"),
    ("grösst", "groß"),
];

/// Irregular pronoun / determiner forms → dictionary lemma.
const IRREGULAR_PRON: &[(&str, &str)] = &[
    ("mich", "ich"),
    ("mir", "ich"),
    ("meiner", "ich"),
    ("dich", "du"),
    ("dir", "du"),
    ("deiner", "du"),
    ("ihn", "er"),
    ("ihm", "er"),
    ("ihr", "sie"),
    ("ihnen", "sie"),
    ("uns", "wir"),
    ("euch", "ihr"),
    ("den", "der"),
    ("dem", "der"),
    ("des", "der"),
    ("dessen", "der"),
    ("deren", "die"),
    ("denen", "die"),
    ("wen", "wer"),
    ("wem", "wer"),
    ("wessen", "wer"),
];

/// Strong, mixed, and irregular German verb paradigms:
/// `(infinitive, &[exact finite forms or stems])`.
///
/// Stems are matched both directly AND with regular person/number/Konjunktiv
/// endings (`-e`, `-st`, `-est`, `-t`, `-et`, `-en`, `-n`) AND with any separable/
/// inseparable prefix + optional `-ge-` / `-zu-`!
const STRONG_VERBS: &[(&str, &[&str])] = &[
    (
        "sein",
        &[
            "bin", "bist", "ist", "sind", "seid", "war", "warst", "wart", "waren", "wär", "wäre",
            "wärest", "wärst", "wären", "wäret", "sei", "seiest", "seist", "seien", "seiet",
            "gewesen", "wesen",
        ],
    ),
    (
        "haben",
        &[
            "hab", "hast", "hat", "habt", "hatt", "hatte", "hattest", "hatten", "hattet", "hätt",
            "hätte", "hättest", "hätten", "hättet", "gehabt",
        ],
    ),
    (
        "werden",
        &[
            "wirst", "wird", "wurd", "wurde", "wurdest", "wurden", "wurdet", "ward", "würd",
            "würde", "würdest", "würden", "würdet", "geworden", "worden",
        ],
    ),
    ("können", &["kann", "kannst", "konnt", "könnt", "gekonnt"]),
    (
        "müssen",
        &[
            "muss", "musst", "muß", "mußt", "musst", "müsst", "müßt", "gemusst", "gemußt",
        ],
    ),
    ("dürfen", &["darf", "darfst", "durft", "dürft", "gedurft"]),
    ("sollen", &["soll", "sollst", "sollt", "gesollt"]),
    ("wollen", &["will", "willst", "wollt", "gewollt"]),
    ("mögen", &["mag", "magst", "mocht", "möcht", "gemocht"]),
    (
        "wissen",
        &[
            "weiß", "weißt", "weiss", "weisst", "wusst", "wußt", "wüsst", "wüßt", "gewusst",
            "gewußt",
        ],
    ),
    ("tun", &["tue", "tust", "tut", "tat", "tät", "getan", "tan"]),
    ("gehen", &["ging", "gegangen", "gangen"]),
    (
        "stehen",
        &["stand", "ständ", "stünd", "gestanden", "standen"],
    ),
    (
        "nehmen",
        &[
            "nimm", "nimmst", "nimmt", "nahm", "nähm", "genommen", "nommen",
        ],
    ),
    ("geben", &["gib", "gibst", "gibt", "gab", "gäb", "gegeben"]),
    (
        "sehen",
        &["sieh", "siehst", "sieht", "sah", "säh", "gesehen"],
    ),
    ("lesen", &["lies", "liest", "las", "läs", "gelesen"]),
    (
        "essen",
        &[
            "iss", "isst", "iß", "ißt", "aß", "ass", "äß", "gegessen", "gessen",
        ],
    ),
    (
        "fressen",
        &[
            "friss",
            "frisst",
            "friß",
            "frißt",
            "fraß",
            "frass",
            "fräß",
            "gefressen",
        ],
    ),
    (
        "vergessen",
        &[
            "vergiss", "vergisst", "vergiß", "vergißt", "vergaß", "vergass", "vergäß",
        ],
    ),
    (
        "messen",
        &[
            "miss", "misst", "miß", "mißt", "maß", "mass", "mäß", "gemessen",
        ],
    ),
    ("treten", &["tritt", "trittst", "trat", "trät", "getreten"]),
    (
        "sprechen",
        &[
            "sprich",
            "sprichst",
            "spricht",
            "sprach",
            "spräch",
            "gesprochen",
            "sprochen",
        ],
    ),
    (
        "brechen",
        &[
            "brich",
            "brichst",
            "bricht",
            "brach",
            "bräch",
            "gebrochen",
            "brochen",
        ],
    ),
    (
        "stechen",
        &[
            "stich",
            "stichst",
            "sticht",
            "stach",
            "stäch",
            "gestochen",
            "stochen",
        ],
    ),
    (
        "treffen",
        &[
            "triff",
            "triffst",
            "trifft",
            "traf",
            "träf",
            "getroffen",
            "troffen",
        ],
    ),
    (
        "helfen",
        &[
            "hilf", "hilfst", "hilft", "half", "hälf", "hülf", "geholfen", "holfen",
        ],
    ),
    (
        "werfen",
        &[
            "wirf", "wirfst", "wirft", "warf", "wärf", "würf", "geworfen", "worfen",
        ],
    ),
    (
        "sterben",
        &[
            "stirb",
            "stirbst",
            "stirbt",
            "starb",
            "stürb",
            "gestorben",
            "storben",
        ],
    ),
    (
        "verderben",
        &[
            "verdirb",
            "verdirbst",
            "verdirbt",
            "verdarb",
            "verdürb",
            "verdorben",
        ],
    ),
    (
        "werben",
        &[
            "wirb", "wirbst", "wirbt", "warb", "würb", "geworben", "worben",
        ],
    ),
    (
        "bergen",
        &[
            "birg", "birgst", "birgt", "barg", "bärg", "geborgen", "borgen",
        ],
    ),
    (
        "gelten",
        &[
            "gilt", "giltst", "galt", "gält", "gölt", "gegolten", "golten",
        ],
    ),
    (
        "schelten",
        &["schilt", "schalt", "schölt", "gescholten", "scholten"],
    ),
    ("kommen", &["kam", "käm", "gekommen"]),
    ("bringen", &["bracht", "brächt", "gebracht"]),
    ("denken", &["dacht", "dächt", "gedacht"]),
    ("kennen", &["kannt", "kennt", "gekannt"]),
    ("nennen", &["nannt", "genannt"]),
    ("rennen", &["rannt", "gerannt"]),
    ("brennen", &["brannt", "gebrannt"]),
    ("senden", &["sandt", "gesandt"]),
    ("wenden", &["wandt", "gewandt"]),
    ("finden", &["fand", "fänd", "gefunden", "funden"]),
    ("binden", &["band", "bänd", "gebunden", "bunden"]),
    ("singen", &["sang", "säng", "gesungen", "sungen"]),
    ("springen", &["sprang", "spräng", "gesprungen", "sprungen"]),
    ("trinken", &["trank", "tränk", "getrunken", "trunken"]),
    ("sinken", &["sank", "sänk", "gesunken", "sunken"]),
    ("stinken", &["stank", "stänk", "gestunken", "stunken"]),
    ("gelingen", &["gelang", "geläng", "gelungen"]),
    ("klingen", &["klang", "kläng", "geklungen", "klungen"]),
    ("dringen", &["drang", "dräng", "gedrungen", "drungen"]),
    ("zwingen", &["zwang", "zwäng", "gezwungen", "zwungen"]),
    (
        "schwingen",
        &["schwang", "schwäng", "geschwungen", "schwungen"],
    ),
    (
        "schwinden",
        &["schwand", "schwänd", "geschwunden", "schwunden"],
    ),
    ("gewinnen", &["gewann", "gewänn", "gewönn", "gewonnen"]),
    ("beginnen", &["begann", "begänn", "begönn", "begonnen"]),
    ("rinnen", &["rann", "ränn", "rönn", "geronnen", "ronnen"]),
    (
        "schwimmen",
        &["schwamm", "schwämm", "schwömm", "geschwommen", "schwommen"],
    ),
    ("spinnen", &["spann", "spönn", "gesponnen", "sponnen"]),
    ("bleiben", &["blieb", "geblieben", "blieben"]),
    ("schreiben", &["schrieb", "geschrieben", "schrieben"]),
    ("treiben", &["trieb", "getrieben", "trieben"]),
    ("reiben", &["rieb", "gerieben", "rieben"]),
    ("steigen", &["stieg", "gestiegen", "stiegen"]),
    ("schweigen", &["schwieg", "geschwiegen", "schwiegen"]),
    ("scheinen", &["schien", "geschienen", "schienen"]),
    ("meiden", &["mied", "gemieden", "mieden"]),
    ("scheiden", &["schied", "geschieden", "schieden"]),
    ("weisen", &["wies", "gewiesen", "wiesen"]),
    ("preisen", &["pries", "gepriesen", "priesen"]),
    ("leihen", &["lieh", "geliehen", "liehen"]),
    ("verzeihen", &["verzieh", "verziehen"]),
    ("gedeihen", &["gedieh", "gediehen"]),
    ("schreien", &["schrie", "geschrien", "geschrieen"]),
    ("speien", &["spie", "gespien"]),
    ("greifen", &["griff", "gegriffen", "griffen"]),
    ("kneifen", &["kniff", "gekniffen", "kniffen"]),
    ("pfeifen", &["pfiff", "gepfiffen", "pfiffen"]),
    ("schleifen", &["schliff", "geschliffen", "schliffen"]),
    ("beißen", &["biss", "biß", "gebissen", "bissen"]),
    ("reißen", &["riss", "riß", "gerissen", "rissen"]),
    (
        "schmeißen",
        &["schmiss", "schmiß", "geschmissen", "schmissen"],
    ),
    ("gleichen", &["glich", "geglichen", "glichen"]),
    ("schleichen", &["schlich", "geschlichen", "schlichen"]),
    ("streichen", &["strich", "gestrichen", "strichen"]),
    ("weichen", &["wich", "gewichen", "wichen"]),
    ("leiden", &["litt", "gelitten", "litten"]),
    ("schneiden", &["schnitt", "geschnitten", "schnitten"]),
    ("reiten", &["ritt", "geritten", "ritten"]),
    ("gleiten", &["glitt", "geglitten", "glitten"]),
    ("schreiten", &["schritt", "geschritten", "schritten"]),
    ("streiten", &["stritt", "gestritten", "stritten"]),
    ("fliegen", &["flog", "flög", "geflogen", "flogen"]),
    ("fliehen", &["floh", "flöh", "geflohen", "flohen"]),
    (
        "fließen",
        &["floss", "floß", "flöss", "flöß", "geflossen", "flossen"],
    ),
    ("frieren", &["fror", "frör", "gefroren", "froren"]),
    (
        "genießen",
        &["genoss", "genoß", "genöss", "genöß", "genossen"],
    ),
    (
        "gießen",
        &["goss", "goß", "göss", "göß", "gegossen", "gossen"],
    ),
    ("kriechen", &["kroch", "kröch", "gekrochen", "krochen"]),
    ("riechen", &["roch", "röch", "gerochen", "rochen"]),
    ("schieben", &["schob", "schöb", "geschoben", "schoben"]),
    (
        "schießen",
        &[
            "schoss",
            "schoß",
            "schöss",
            "schöß",
            "geschossen",
            "schossen",
        ],
    ),
    (
        "schließen",
        &[
            "schloss",
            "schloß",
            "schlöss",
            "schlöß",
            "geschlossen",
            "schlossen",
        ],
    ),
    ("verlieren", &["verlor", "verlör", "verloren"]),
    ("wiegen", &["wog", "wög", "gewogen", "wogen"]),
    ("ziehen", &["zog", "zög", "gezogen", "zogen"]),
    ("biegen", &["bog", "bög", "gebogen", "bogen"]),
    ("bieten", &["bot", "böt", "geboten", "boten"]),
    ("lügen", &["log", "lög", "gelogen", "logen"]),
    ("trügen", &["trog", "trög", "getrogen", "trogen"]),
    ("saufen", &["säuf", "soff", "söff", "gesoffen", "soffen"]),
    ("saugen", &["sog", "sög", "gesogen", "sogen"]),
    ("fahren", &["fähr", "fuhr", "führ", "gefahren"]),
    ("tragen", &["träg", "trug", "trüg", "getragen"]),
    ("schlagen", &["schläg", "schlug", "schlüg", "geschlagen"]),
    ("graben", &["gräb", "grub", "grüb", "gegraben"]),
    ("laden", &["läd", "lud", "lüd", "geladen"]),
    ("wachsen", &["wächs", "wuchs", "wüchs", "gewachsen"]),
    ("waschen", &["wäsch", "wusch", "wüsch", "gewaschen"]),
    ("backen", &["bäck", "buk", "bük", "gebacken"]),
    ("schaffen", &["schuf", "schüf", "geschaffen"]),
    ("fallen", &["fäll", "fiel", "gefallen"]),
    ("halten", &["hält", "hielt", "gehalten"]),
    ("lassen", &["läss", "läß", "ließ", "liess", "gelassen"]),
    ("raten", &["rät", "riet", "geraten"]),
    ("schlafen", &["schläf", "schlief", "geschlafen"]),
    ("braten", &["brät", "briet", "gebraten"]),
    ("blasen", &["bläs", "blies", "geblasen"]),
    ("fangen", &["fäng", "fing", "gefangen"]),
    ("hängen", &["hing", "gehangen", "hangen"]),
    ("laufen", &["läuf", "lief", "gelaufen"]),
    ("rufen", &["rief", "gerufen"]),
    ("stoßen", &["stöß", "stöss", "stieß", "stiess", "gestoßen"]),
    ("heißen", &["hieß", "hiess", "geheißen"]),
    ("hauen", &["hieb", "gehauen"]),
    ("sitzen", &["saß", "sass", "säß", "gesessen", "sessen"]),
    ("liegen", &["lag", "läg", "gelegen", "legen"]),
    ("bitten", &["bat", "bät", "gebeten", "beten"]),
    ("heben", &["hob", "höb", "gehoben", "hoben"]),
    ("weben", &["wob", "wöb", "gewoben", "woben"]),
    ("bewegen", &["bewog", "bewög", "bewogen"]),
    (
        "schwören",
        &[
            "schwor",
            "schwur",
            "schwör",
            "schwür",
            "geschworen",
            "schworen",
        ],
    ),
    (
        "löschen",
        &["lisch", "losch", "lösch", "geloschen", "loschen"],
    ),
    (
        "schrecken",
        &["schrick", "schrak", "schräk", "geschrocken", "schrocken"],
    ),
    (
        "fechten",
        &["ficht", "focht", "föcht", "gefochten", "fochten"],
    ),
    (
        "flechten",
        &["flicht", "flocht", "flöcht", "geflochten", "flochten"],
    ),
    (
        "quellen",
        &["quill", "quoll", "quöll", "gequollen", "quollen"],
    ),
    (
        "schmelzen",
        &["schmilz", "schmolz", "schmölz", "geschmolzen", "schmolzen"],
    ),
    (
        "schwellen",
        &["schwill", "schwoll", "schwöll", "geschwollen", "schwollen"],
    ),
    (
        "empfehlen",
        &["empfiehl", "empfahl", "empfähl", "empföhl", "empfohlen"],
    ),
    (
        "befehlen",
        &["befiehl", "befahl", "befähl", "beföhl", "befohlen"],
    ),
    (
        "stehlen",
        &["stiehl", "stahl", "stähl", "stohl", "gestohlen", "stohlen"],
    ),
    ("gebären", &["gebier", "gebar", "gebär", "geboren"]),
    ("geschehen", &["geschieh", "geschah", "geschäh"]),
    (
        "dreschen",
        &["drisch", "drosch", "drösch", "gedroschen", "droschen"],
    ),
    ("gären", &["gor", "gör", "gegoren"]),
    ("klimmen", &["klomm", "klömm", "geklommen", "klommen"]),
    ("melken", &["molk", "mölk", "gemolken", "molken"]),
    ("scheren", &["schor", "schör", "geschoren", "schoren"]),
    ("sieden", &["sott", "sött", "gesotten", "sotten"]),
    (
        "sprießen",
        &["spross", "sproß", "spröss", "gesprossen", "sprossen"],
    ),
    ("triefen", &["troff", "tröff", "getroffen"]),
    (
        "verdrießen",
        &["verdross", "verdroß", "verdröss", "verdrossen"],
    ),
    ("wägen", &["wog", "wög", "gewogen"]),
];

fn strong_verb_map() -> &'static HashMap<&'static str, Vec<&'static str>> {
    static MAP: OnceLock<HashMap<&'static str, Vec<&'static str>>> = OnceLock::new();
    MAP.get_or_init(|| {
        let mut m: HashMap<&'static str, Vec<&'static str>> = HashMap::new();
        for &(inf, stems) in STRONG_VERBS {
            for &s in stems {
                let entry = m.entry(s).or_default();
                if !entry.contains(&inf) {
                    entry.push(inf);
                }
            }
        }
        m
    })
}

/// Produce `ß` ↔ `ss` variants (excluding `word` itself).
pub fn sz_variants(word: &str) -> Vec<String> {
    let mut out = Vec::new();
    if word.contains('ß') {
        out.push(word.replace('ß', "ss"));
    }
    if word.contains("ss") {
        // Replace each occurrence of "ss" with "ß" (plus all-at-once).
        let all = word.replace("ss", "ß");
        if all != word {
            out.push(all);
        }
        let mut start = 0;
        while let Some(pos) = word[start..].find("ss") {
            let abs = start + pos;
            let mut v = String::with_capacity(word.len());
            v.push_str(&word[..abs]);
            v.push('ß');
            v.push_str(&word[abs + 2..]);
            if v != word && !out.contains(&v) {
                out.push(v);
            }
            start = abs + 1;
        }
    }
    out
}

/// Reverse the last umlaut in `s` (`äu`→`au`, `ä`→`a`, `ö`→`o`, `ü`→`u`).
fn reverse_last_umlaut(s: &str) -> Option<String> {
    if let Some(pos) = s.rfind("äu") {
        let mut out = String::with_capacity(s.len());
        out.push_str(&s[..pos]);
        out.push_str("au");
        out.push_str(&s[pos + "äu".len()..]);
        return Some(out);
    }
    if let Some(pos) = s.rfind("Äu") {
        let mut out = String::with_capacity(s.len());
        out.push_str(&s[..pos]);
        out.push_str("Au");
        out.push_str(&s[pos + "Äu".len()..]);
        return Some(out);
    }
    let mut last: Option<(usize, char, char)> = None;
    for (i, ch) in s.char_indices() {
        let repl = match ch {
            'ä' => Some('a'),
            'ö' => Some('o'),
            'ü' => Some('u'),
            'Ä' => Some('A'),
            'Ö' => Some('O'),
            'Ü' => Some('U'),
            _ => None,
        };
        if let Some(r) = repl {
            last = Some((i, ch, r));
        }
    }
    let (idx, ch, r) = last?;
    let mut out = String::with_capacity(s.len());
    out.push_str(&s[..idx]);
    out.push(r);
    out.push_str(&s[idx + ch.len_utf8()..]);
    Some(out)
}

/// Try matching `stem` (and stripping regular verbal endings off `stem`) against the strong-verb map.
fn match_strong_stem(form: &str, prefix: &str, trace: &'static str, out: &mut Vec<Candidate>) {
    let smap = strong_verb_map();
    let mut try_key = |key: &str| {
        if let Some(infs) = smap.get(key) {
            for &inf in infs {
                let full = if prefix.is_empty() {
                    inf.to_owned()
                } else {
                    format!("{prefix}{inf}")
                };
                out.push(Candidate::new(full, trace, pos::VERB));
            }
        }
    };

    try_key(form);
    for suf in [
        "test", "est", "ten", "tet", "en", "st", "et", "te", "e", "t", "n",
    ] {
        if let Some(base) = form.strip_suffix(suf)
            && base.len() >= 2
        {
            try_key(base);
        }
    }
}

/// Core German verb deinflection on a lowercase `word` (without outer participial declension).
fn deinflect_verb_lower(word: &str, out: &mut Vec<Candidate>) {
    if word.len() < 2 {
        return;
    }

    // 1. Direct strong/irregular stem match
    match_strong_stem(word, "", "strong verb", out);

    // 2. Separable prefix + `-ge-` or `-zu-` infix (`angerufen`, `anzurufen`, `aufgemacht`, `einzukaufen`)
    for &pref in SEPARABLE_PREFIXES {
        if let Some(rest) = word.strip_prefix(pref)
            && rest.len() >= 4
        {
            if let Some(after_ge) = rest.strip_prefix("ge")
                && after_ge.len() >= 2
            {
                // Strong participle stem (`angerufen`, `aufgenommen`, `zurückgekommen`)
                match_strong_stem(after_ge, pref, "past participle", out);
                // Weak participle (`aufgemacht` → `aufmachen`, `eingekauft` → `einkaufen`, `abgearbeitet` → `abarbeiten`)
                if let Some(stem) = after_ge.strip_suffix("et")
                    && stem.len() >= 2
                {
                    out.push(Candidate::new(
                        format!("{pref}{stem}en"),
                        "past participle",
                        pos::VERB,
                    ));
                }
                if let Some(stem) = after_ge.strip_suffix('t')
                    && stem.len() >= 2
                {
                    out.push(Candidate::new(
                        format!("{pref}{stem}en"),
                        "past participle",
                        pos::VERB,
                    ));
                    out.push(Candidate::new(
                        format!("{pref}{stem}n"),
                        "past participle",
                        pos::VERB,
                    ));
                }
                if after_ge.ends_with("en") {
                    out.push(Candidate::new(
                        format!("{pref}{after_ge}"),
                        "past participle",
                        pos::VERB,
                    ));
                }
            }
            if let Some(after_zu) = rest.strip_prefix("zu")
                && after_zu.len() >= 3
            {
                // `anzurufen` → `anrufen`, `einzukaufen` → `einkaufen`
                if after_zu.ends_with("en")
                    || after_zu.ends_with("eln")
                    || after_zu.ends_with("ern")
                {
                    out.push(Candidate::new(
                        format!("{pref}{after_zu}"),
                        "zu-infinitive",
                        pos::VERB,
                    ));
                }
                // Gerundive participle stem (`anzunehmend` → `annehmen`)
                if let Some(stem) = after_zu.strip_suffix('d')
                    && stem.ends_with("en")
                {
                    out.push(Candidate::new(
                        format!("{pref}{stem}"),
                        "zu-participle",
                        pos::VERB,
                    ));
                }
            }
            // Prefixed strong verb without `ge-` (`anrief` → `anrufen`, `aufstand` → `aufstehen`)
            match_strong_stem(rest, pref, "prefixed strong verb", out);
        }
    }

    // 3. Inseparable prefix + strong stem (`verstand` → `verstehen`, `entschied` → `entscheiden`, `missverstand` → `missverstehen`)
    for &pref in INSEPARABLE_PREFIXES {
        if let Some(rest) = word.strip_prefix(pref)
            && rest.len() >= 2
        {
            match_strong_stem(rest, pref, "strong verb", out);
            // Double prefix like `miss` + `ver` + `stand`
            for &pref2 in INSEPARABLE_PREFIXES {
                if let Some(rest2) = rest.strip_prefix(pref2)
                    && rest2.len() >= 2
                {
                    let combined = format!("{pref}{pref2}");
                    match_strong_stem(rest2, &combined, "strong verb", out);
                }
            }
        }
    }

    // 4. Simple `ge-` past participle (`gemacht` → `machen`, `gearbeitet` → `arbeiten`, `gesehen` → `sehen`)
    if let Some(after_ge) = word.strip_prefix("ge")
        && after_ge.len() >= 3
    {
        match_strong_stem(after_ge, "", "past participle", out);
        if let Some(stem) = after_ge.strip_suffix("et")
            && stem.len() >= 2
        {
            out.push(Candidate::new(
                format!("{stem}en"),
                "past participle",
                pos::VERB,
            ));
        }
        if let Some(stem) = after_ge.strip_suffix('t')
            && stem.len() >= 2
        {
            out.push(Candidate::new(
                format!("{stem}en"),
                "past participle",
                pos::VERB,
            ));
            out.push(Candidate::new(
                format!("{stem}n"),
                "past participle",
                pos::VERB,
            ));
        }
        if after_ge.ends_with("en") {
            out.push(Candidate::new(after_ge, "past participle", pos::VERB));
        }
    }

    // 5. Present participle (`laufend` → `laufen`, `handelnd` → `handeln`)
    if let Some(stem) = word.strip_suffix('d')
        && (stem.ends_with("en") || stem.ends_with("ln") || stem.ends_with("rn"))
    {
        out.push(Candidate::new(
            stem,
            "present participle",
            pos::VERB | pos::ADJ,
        ));
    }

    // 6. Regular present & preterite verb endings first, then bare imperative stem (`ruf` → `rufen`,
    // `mach` → `machen`) so `-t` forms like `macht` always try `machen` before `machten`.
    let reg_endings: &[(&str, &str)] = &[
        ("etest", "preterite"),
        ("eten", "preterite"),
        ("etet", "preterite"),
        ("ete", "preterite"),
        ("test", "preterite"),
        ("ten", "preterite"),
        ("tet", "preterite"),
        ("te", "preterite"),
        ("est", "verb"),
        ("st", "verb"),
        ("et", "verb"),
        ("en", "verb"),
        ("t", "verb"),
        ("e", "verb"),
    ];
    for &(suf, trace) in reg_endings {
        if let Some(stem) = word.strip_suffix(suf)
            && stem.len() >= 2
        {
            out.push(Candidate::new(format!("{stem}en"), trace, pos::VERB));
            // `-eln` / `-ern` verbs (`handle` → `handeln`, `ändre` → `ändern`, `lächle` → `lächeln`)
            if stem.ends_with('l') || stem.ends_with('r') {
                out.push(Candidate::new(format!("{stem}n"), trace, pos::VERB));
                if let Some(pre) = stem.strip_suffix('l')
                    && !pre.ends_with('e')
                    && pre.len() >= 2
                {
                    out.push(Candidate::new(format!("{pre}eln"), trace, pos::VERB));
                }
                if let Some(pre) = stem.strip_suffix('r')
                    && !pre.ends_with('e')
                    && pre.len() >= 2
                {
                    out.push(Candidate::new(format!("{pre}ern"), trace, pos::VERB));
                }
            }
            // 2sg/3sg stem umlaut reversal (`fährst`→`fahren`, `läufst`→`laufen`, `stößt`→`stoßen`)
            if matches!(suf, "st" | "t")
                && let Some(unuml) = reverse_last_umlaut(stem)
            {
                out.push(Candidate::new(format!("{unuml}en"), trace, pos::VERB));
            }
        }
    }
    if word.chars().count() >= 3 && !word.ends_with("en") {
        out.push(Candidate::new(format!("{word}en"), "imperative", pos::VERB));
    }
}

/// Deinflect German adjectives (declensions, comparatives, superlatives, syncope, irregulars).
fn deinflect_adj_lower(word: &str, out: &mut Vec<Candidate>) {
    if word.len() < 3 {
        return;
    }

    // Strip adjective declension endings first, then test base / comparative / superlative.
    let mut bases: Vec<(&str, &'static str)> = vec![(word, "")];
    for suf in ["em", "en", "er", "es", "e"] {
        if let Some(stem) = word.strip_suffix(suf)
            && stem.len() >= 2
        {
            bases.push((stem, "declension"));
        }
    }

    for &(stem, decl_trace) in &bases {
        // Irregular comparative/superlative stems (`besser`/`best`→`gut`, `größer`/`größt`→`groß`, `höher`→`hoch`)
        for &(form, lemma) in IRREGULAR_ADJ {
            if stem == form {
                out.push(Candidate::new(lemma, "adjective", pos::ADJ | pos::ADV));
            }
        }

        if !decl_trace.is_empty() {
            out.push(Candidate::new(stem, decl_trace, pos::ADJ));
            // Syncope restoration (`dunklen`→`dunkel`, `teuren`→`teuer`, `edlen`→`edel`)
            if let Some(pre) = stem.strip_suffix('l')
                && !pre.ends_with('e')
                && pre.len() >= 2
            {
                out.push(Candidate::new(format!("{pre}el"), decl_trace, pos::ADJ));
            }
            if let Some(pre) = stem.strip_suffix('r')
                && !pre.ends_with('e')
                && pre.len() >= 2
            {
                out.push(Candidate::new(format!("{pre}er"), decl_trace, pos::ADJ));
            }
            // Participial adjectives (`abgeschlossene`→`abschließen`, `aufgemachten`→`aufmachen`, `anzunehmender`→`annehmen`)
            deinflect_verb_lower(stem, out);
        }

        // Comparative `-er` (`älter`→`alt`, `jüngeren`→`jung`, `schöner`→`schön`)
        if let Some(comp) = stem.strip_suffix("er")
            && comp.len() >= 2
        {
            out.push(Candidate::new(comp, "comparative", pos::ADJ | pos::ADV));
            out.push(Candidate::new(format!("{comp}e"), "comparative", pos::ADJ));
            if let Some(unuml) = reverse_last_umlaut(comp) {
                out.push(Candidate::new(unuml, "comparative", pos::ADJ | pos::ADV));
            }
        }

        // Superlative `-est` / `-st` (`älteste`→`alt`, `kürzesten`→`kurz`, `kleinsten`→`klein`)
        for ssuf in ["est", "st"] {
            if let Some(sup) = stem.strip_suffix(ssuf)
                && sup.len() >= 2
            {
                out.push(Candidate::new(sup, "superlative", pos::ADJ | pos::ADV));
                out.push(Candidate::new(format!("{sup}e"), "superlative", pos::ADJ));
                if let Some(unuml) = reverse_last_umlaut(sup) {
                    out.push(Candidate::new(unuml, "superlative", pos::ADJ | pos::ADV));
                }
            }
        }
    }
}

/// Deinflect German capitalized nouns (plurals, genitive/dative case endings, umlaut reversal).
fn deinflect_noun_cap(cap: &str, out: &mut Vec<Candidate>) {
    if cap.chars().count() < 3 {
        return;
    }

    // `-innen` → `-in` + masculine stem (`Lehrerinnen` → `Lehrerin`, `Lehrer`)
    if let Some(stem) = cap.strip_suffix("innen")
        && stem.chars().count() >= 3
    {
        out.push(Candidate::new(format!("{stem}in"), "plural", pos::NOUN));
        out.push(Candidate::new(stem, "plural", pos::NOUN));
    }
    if let Some(stem) = cap.strip_suffix("nen")
        && stem.chars().count() >= 3
    {
        out.push(Candidate::new(stem, "plural", pos::NOUN));
    }

    // Standard noun case/plural suffixes
    let noun_endings: &[(&str, &str)] = &[
        ("ens", "case"),
        ("ern", "plural/case"),
        ("en", "plural/case"),
        ("er", "plural"),
        ("es", "genitive"),
        ("e", "plural/case"),
        ("n", "plural/case"),
        ("s", "plural/genitive"),
    ];
    for &(suf, trace) in noun_endings {
        if let Some(stem) = cap.strip_suffix(suf)
            && stem.chars().count() >= 2
        {
            out.push(Candidate::new(stem, trace, pos::NOUN));
            // Umlaut reversal (`Häuser`→`Haus`, `Bücher`→`Buch`, `Ärzte`→`Arzt`, `Mäuse`→`Maus`)
            if matches!(suf, "er" | "ern" | "e" | "en" | "n")
                && let Some(unuml) = reverse_last_umlaut(stem)
            {
                out.push(Candidate::new(unuml, trace, pos::NOUN));
            }
        }
    }
}

/// Produce all candidate German dictionary lemmas for `surface`, preserving German
/// capitalization so nouns (`Haus`, `Weg`) stay distinct from lowercase verbs/adverbs
/// (`weg`, `gehen`) while sentence-initial capitalized verbs still resolve cleanly.
pub fn deinflect(surface: &str) -> Vec<Candidate> {
    let norm = normalize_apostrophes(surface.trim());
    if norm.is_empty() {
        return Vec::new();
    }
    let lower = norm.to_lowercase();
    let starts_upper = norm.chars().next().is_some_and(char::is_uppercase);
    let mut out = Vec::with_capacity(32);

    // 0. Exact surface first (German case-sensitive priority: `Weg` prefers `Weg` over `weg`)
    out.push(Candidate::exact(norm.clone()));
    if starts_upper && lower != norm {
        out.push(Candidate::exact(lower.clone()));
    }

    // 1. Preposition-article contractions (`im`→`in`, `zum`→`zu`, `aufs`→`auf`)
    for &(form, prep) in PREP_CONTRACTIONS {
        if lower == form {
            out.push(Candidate::new(prep, "contraction", pos::PREP));
        }
    }

    // 2. Irregular pronouns / determiners
    for &(form, lemma) in IRREGULAR_PRON {
        if lower == form {
            out.push(Candidate::new(lemma, "case", pos::PRON | pos::DET));
        }
    }

    // 3. Capitalized nouns (always run on capitalized surface; also offer capitalized
    //    exact candidate if user searched lowercase in Ctrl+F)
    if starts_upper {
        deinflect_noun_cap(&norm, &mut out);
    }

    // 4. Verbs & adjectives (on lowercase, handling both mid-sentence lowercase AND sentence-initial caps)
    deinflect_verb_lower(&lower, &mut out);
    deinflect_adj_lower(&lower, &mut out);

    // If lowercase input might be a German noun (e.g. user typed `häuser` in search),
    // also generate capitalized noun candidates as secondary hits.
    if !starts_upper && lower.chars().count() >= 3 {
        let cap = capitalize_first(&lower);
        out.push(Candidate::fallback(cap.clone(), "noun case", pos::NOUN));
        let mut cap_cands = Vec::new();
        deinflect_noun_cap(&cap, &mut cap_cands);
        for mut c in cap_cands {
            c.fallback = true;
            out.push(c);
        }
    }

    // 5. `ß` ↔ `ss` orthographic fallback (Swiss German / pre-1996 `daß`, `muß`, `wußte`, `Strasse`)
    let sz_base = sz_variants(&norm);
    for var in sz_base {
        let var_lower = var.to_lowercase();
        out.push(Candidate::fallback(var.clone(), "ß/ss spelling", pos::ANY));
        if var_lower != var {
            out.push(Candidate::fallback(
                var_lower.clone(),
                "ß/ss spelling",
                pos::ANY,
            ));
        }
        let mut sub = Vec::new();
        if starts_upper {
            deinflect_noun_cap(&var, &mut sub);
        }
        deinflect_verb_lower(&var_lower, &mut sub);
        deinflect_adj_lower(&var_lower, &mut sub);
        for mut c in sub {
            c.fallback = true;
            out.push(c);
        }
    }

    dedup_candidates(out, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn has(surface: &str, expected: &str) -> bool {
        deinflect(surface).iter().any(|c| c.text == expected)
    }

    #[test]
    fn strong_and_prefixed_german_verbs() {
        assert!(has("angerufen", "anrufen"));
        assert!(has("anzurufen", "anrufen"));
        assert!(has("aufgenommen", "aufnehmen"));
        assert!(has("abgeschlossene", "abschließen"));
        assert!(has("anzunehmender", "annehmen"));
        assert!(has("aufgemachten", "aufmachen"));
        assert!(has("einzukaufen", "einkaufen"));
        assert!(has("missverstand", "missverstehen"));
        assert!(has("herausgefunden", "herausfinden"));
        assert!(has("zurückgekommen", "zurückkommen"));
        assert!(has("sprichst", "sprechen"));
        assert!(has("fährt", "fahren"));
        assert!(has("läuft", "laufen"));
        assert!(has("stößt", "stoßen"));
        assert!(has("wäre", "sein"));
        assert!(has("gewesen", "sein"));
        assert!(has("wußte", "wissen"));
        assert!(has("handelt", "handeln"));
        assert!(has("handle", "handeln"));
    }

    #[test]
    fn german_nouns_adjectives_contractions_and_sz() {
        assert!(has("Häuser", "Haus"));
        assert!(has("Bücher", "Buch"));
        assert!(has("Männer", "Mann"));
        assert!(has("Ärzte", "Arzt"));
        assert!(has("Nächte", "Nacht"));
        assert!(has("Hände", "Hand"));
        assert!(has("Wörter", "Wort"));
        assert!(has("Mäuse", "Maus"));
        assert!(has("Lehrerinnen", "Lehrerin"));
        assert!(has("größeren", "groß"));
        assert!(has("besseres", "gut"));
        assert!(has("höchste", "hoch"));
        assert!(has("dunklen", "dunkel"));
        assert!(has("im", "in"));
        assert!(has("zum", "zu"));
        assert!(has("aufs", "auf"));
        assert!(has("daß", "dass"));
        assert!(has("Strasse", "Straße"));
        // Case sensitivity preserved: `Weg` ranks exact `Weg` first!
        let cands = deinflect("Weg");
        assert_eq!(cands[0].text, "Weg");
    }
}
