//! Clean-room French morphological deinflector: 3 verb groups + spelling-change
//! subclasses, literary tenses (passé simple & imparfait du subjonctif), ~90
//! irregular paradigms with automatic prefix projection, elisions (`l'`, `d'`,
//! `qu'`), preposition-article contractions (`du`/`au`), hyphenated enclitics &
//! euphonic `-t-` (`dit-il`, `parle-t-elle`, `va-t'en`), noun/adjective gender
//! & plural rules, and discontinuous negation/reflexive matching.
//!
//! Written from public reference grammars (`docs/european-deinflection-spec.md`).

use crate::eu_morph::{
    Candidate, dedup_candidates, normalize_apostrophes, pos, tokenize_latin_spans,
};
use std::collections::HashMap;
use std::ops::Range;
use std::sync::OnceLock;

/// Discontinuous French match (`ne … pas`, `se … rendre compte`, `s'est assise`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrDiscontinuousMatch {
    /// Combined dictionary headword, e.g. `"ne … pas"` or `"s'asseoir"`.
    pub lemma: String,
    pub primary_span: Range<usize>,
    pub secondary_span: Range<usize>,
    pub trace: String,
}

/// Lexicalized French apostrophe words that must stay intact before elision splitting.
pub const LEXICAL_APOSTROPHE_WORDS: &[&str] = &[
    "aujourd'hui",
    "quelqu'un",
    "quelqu'une",
    "quelqu'uns",
    "quelqu'unes",
    "presqu'île",
    "d'accord",
    "d'abord",
    "d'ailleurs",
    "d'habitude",
    "d'autant",
    "d'emblée",
    "d'entre",
    "entr'ouvrir",
    "entr'aider",
    "prud'homme",
    "chef-d'œuvre",
    "hors-d'œuvre",
    "main-d'œuvre",
];

/// French elided prefixes (`l'`, `d'`, `qu'`, …) → dictionary lemma(s) when hovering the prefix itself.
pub const ELISION_PREFIXES: &[(&str, &[&str])] = &[
    ("jusqu'", &["jusque"]),
    ("lorsqu'", &["lorsque"]),
    ("puisqu'", &["puisque"]),
    ("quoiqu'", &["quoique"]),
    ("presqu'", &["presque"]),
    ("quelqu'", &["quelque"]),
    ("qu'", &["que"]),
    ("l'", &["le", "la"]),
    ("d'", &["de"]),
    ("j'", &["je"]),
    ("n'", &["ne"]),
    ("s'", &["se", "si"]),
    ("c'", &["ce"]),
    ("m'", &["me"]),
    ("t'", &["te"]),
];

/// Split a French elided token (`l'homme` → `Some(("l'", "homme"))`), keeping
/// lexicalized words (`aujourd'hui`, `quelqu'un`) intact.
pub fn split_elision(token: &str) -> Option<(&'static str, String)> {
    let norm = normalize_apostrophes(token).to_lowercase();
    if LEXICAL_APOSTROPHE_WORDS.contains(&norm.as_str()) {
        return None;
    }
    for &(pref, _) in ELISION_PREFIXES {
        if let Some(rest) = norm.strip_prefix(pref)
            && !rest.is_empty()
        {
            return Some((pref, rest.to_owned()));
        }
    }
    None
}

/// Lexicalized hyphenated French words tried whole before stripping enclitics.
const LEXICAL_HYPHEN_WORDS: &[&str] = &[
    "peut-être",
    "c'est-à-dire",
    "arc-en-ciel",
    "rendez-vous",
    "grand-mère",
    "grand-père",
    "avant-hier",
    "après-midi",
    "au-dessus",
    "au-dessous",
    "au-delà",
    "vis-à-vis",
    "tout-à-fait",
    "sur-le-champ",
    "par-dessus",
    "par-dessous",
    "celui-ci",
    "celui-là",
    "celle-ci",
    "celle-là",
    "ceux-ci",
    "ceux-là",
    "celles-ci",
    "celles-là",
    "là-bas",
    "là-haut",
    "là-dedans",
    "moi-même",
    "toi-même",
    "lui-même",
    "elle-même",
    "soi-même",
    "nous-mêmes",
    "vous-mêmes",
    "eux-mêmes",
    "elles-mêmes",
];

/// Hyphenated enclitic & inversion suffixes (ordered longest-first).
const ENCLITIC_SUFFIXES: &[&str] = &[
    "-t-elles", "-t-ils", "-t-elle", "-t-il", "-t-on", "-m'en", "-t'en", "-l'en", "-nous", "-vous",
    "-elles", "-leur", "-elle", "-moi", "-toi", "-lui", "-les", "-ils", "-ce", "-je", "-tu", "-il",
    "-on", "-le", "-la", "-en", "-y",
];

/// Strip trailing French hyphenated enclitics (`dit-il` → `dit`, `parle-t-elle` → `parle`,
/// `donne-le-moi` → `donne`, `va-t'en` → `va`).
pub fn strip_enclitics(word: &str) -> Option<String> {
    if LEXICAL_HYPHEN_WORDS.contains(&word) {
        return None;
    }
    let mut cur = word;
    let mut stripped = false;
    loop {
        let mut matched = false;
        for &suf in ENCLITIC_SUFFIXES {
            if let Some(stem) = cur.strip_suffix(suf)
                && stem.chars().count() >= 1
            {
                cur = stem;
                stripped = true;
                matched = true;
                break;
            }
        }
        if !matched {
            break;
        }
    }
    stripped.then(|| cur.to_owned())
}

/// Preposition-article contractions: `(surface, lemmas)`.
const PREP_CONTRACTIONS: &[(&str, &[&str])] = &[
    ("du", &["de", "le"]),
    ("des", &["de", "le"]),
    ("au", &["à", "le"]),
    ("aux", &["à", "le"]),
    ("duquel", &["de", "lequel"]),
    ("desquels", &["de", "lequel"]),
    ("desquelles", &["de", "lequel"]),
    ("auquel", &["à", "lequel"]),
    ("auxquels", &["à", "lequel"]),
    ("auxquelles", &["à", "lequel"]),
];

/// Productive French verbal prefixes for irregular verb projection
/// (`comprit`→`comprendre`, `revint`→`revenir`, `défit`→`défaire`, `soutint`→`soutenir`).
const VERB_PREFIXES: &[&str] = &[
    "entre", "inter", "trans", "contre", "avant", "pour", "sous", "main", "sur", "par", "pré",
    "pro", "sou", "com", "con", "dés", "per", "sub", "re", "ré", "dé", "ap", "ac", "ob", "ab",
    "ad", "en", "em", "im", "in", "a", "é",
];

/// Irregular French verb paradigms: `(infinitive, &[exact forms or stems])`.
/// Covers present, imperfect, passé simple, future/conditional, subjunctive,
/// imparfait du subjonctif, and past participles.
const IRREGULAR_VERBS: &[(&str, &[&str])] = &[
    (
        "être",
        &[
            "suis", "es", "est", "sommes", "êtes", "sont", "étais", "était", "étions", "étiez",
            "étaient", "étant", "été", "fus", "fut", "fûmes", "fûtes", "furent", "serai", "seras",
            "sera", "serons", "serez", "seront", "serais", "serait", "serions", "seriez",
            "seraient", "sois", "soit", "soyons", "soyez", "soient", "fusse", "fusses", "fût",
            "fussions", "fussiez", "fussent",
        ],
    ),
    (
        "avoir",
        &[
            "ai", "as", "a", "avons", "avez", "ont", "avais", "avait", "avions", "aviez",
            "avaient", "ayant", "eu", "eue", "eus", "eues", "eut", "eûmes", "eûtes", "eurent",
            "aurai", "auras", "aura", "aurons", "aurez", "auront", "aurais", "aurait", "aurions",
            "auriez", "auraient", "aie", "aies", "ait", "ayons", "ayez", "aient", "eusse",
            "eusses", "eût", "eussions", "eussiez", "eussent",
        ],
    ),
    (
        "aller",
        &[
            "vais", "vas", "va", "allons", "allez", "vont", "irai", "iras", "ira", "irons", "irez",
            "iront", "irais", "irait", "irions", "iriez", "iraient", "aille", "ailles", "aillent",
        ],
    ),
    (
        "faire",
        &[
            "fais",
            "fait",
            "faisons",
            "faites",
            "font",
            "faisais",
            "faisait",
            "faisions",
            "faisiez",
            "faisaient",
            "faisant",
            "faite",
            "faits",
            "faites",
            "fis",
            "fit",
            "fîmes",
            "fîtes",
            "firent",
            "ferai",
            "feras",
            "fera",
            "ferons",
            "ferez",
            "feront",
            "ferais",
            "ferait",
            "ferions",
            "feriez",
            "feraient",
            "fasse",
            "fasses",
            "fassions",
            "fassiez",
            "fassent",
            "fisse",
            "fisses",
            "fît",
            "fissions",
            "fissiez",
            "fissent",
        ],
    ),
    (
        "dire",
        &[
            "dis", "dit", "disons", "dites", "disent", "disais", "disait", "disions", "disiez",
            "disaient", "disant", "dite", "dits", "dîmes", "dîtes", "dirent", "disse", "disses",
            "dît", "dirai", "diras", "dira", "dirons", "direz", "diront", "dirais", "dirait",
            "dirions", "diriez", "diraient",
        ],
    ),
    (
        "pouvoir",
        &[
            "peux",
            "puis",
            "peut",
            "pouvons",
            "pouvez",
            "peuvent",
            "pouvais",
            "pouvait",
            "pouvions",
            "pouviez",
            "pouvaient",
            "pouvant",
            "pu",
            "pus",
            "put",
            "pûmes",
            "pûtes",
            "purent",
            "pourrai",
            "pourras",
            "pourra",
            "pourrons",
            "pourrez",
            "pourront",
            "pourrais",
            "pourrait",
            "pourrions",
            "pourriez",
            "pourraient",
            "puisse",
            "puisses",
            "puissions",
            "puissiez",
            "puissent",
            "pusse",
            "pusses",
            "pût",
            "pussions",
            "pussiez",
            "pussent",
        ],
    ),
    (
        "vouloir",
        &[
            "veux",
            "veut",
            "voulons",
            "voulez",
            "veulent",
            "voulais",
            "voulait",
            "voulions",
            "vouliez",
            "voulaient",
            "voulant",
            "voulu",
            "voulue",
            "voulus",
            "voulues",
            "voulut",
            "voulûmes",
            "voulûtes",
            "voulurent",
            "voudrai",
            "voudras",
            "voudra",
            "voudrons",
            "voudrez",
            "voudront",
            "voudrais",
            "voudrait",
            "voudrions",
            "voudriez",
            "voudraient",
            "veuille",
            "veuilles",
            "veuillons",
            "veuillez",
            "veuillent",
            "voulût",
        ],
    ),
    (
        "savoir",
        &[
            "sais",
            "sait",
            "savons",
            "savez",
            "savent",
            "savais",
            "savait",
            "savions",
            "saviez",
            "savaient",
            "sachant",
            "su",
            "sue",
            "sus",
            "sues",
            "sut",
            "sûmes",
            "sûtes",
            "surent",
            "saurai",
            "sauras",
            "saura",
            "saurons",
            "saurez",
            "sauront",
            "saurais",
            "saurait",
            "saurions",
            "sauriez",
            "sauraient",
            "sache",
            "saches",
            "sachons",
            "sachez",
            "sachent",
            "susse",
            "sût",
        ],
    ),
    (
        "devoir",
        &[
            "dois",
            "doit",
            "devons",
            "devez",
            "doivent",
            "devais",
            "devait",
            "devions",
            "deviez",
            "devaient",
            "devant",
            "dû",
            "due",
            "dus",
            "dues",
            "dut",
            "dûmes",
            "dûtes",
            "durent",
            "devrai",
            "devras",
            "devra",
            "devrons",
            "devrez",
            "devront",
            "devrais",
            "devrait",
            "devrions",
            "devriez",
            "devraient",
            "doive",
            "doives",
            "dût",
        ],
    ),
    (
        "voir",
        &[
            "vois",
            "voit",
            "voyons",
            "voyez",
            "voient",
            "voyais",
            "voyait",
            "voyions",
            "voyiez",
            "voyaient",
            "voyant",
            "vu",
            "vue",
            "vus",
            "vues",
            "vis",
            "vit",
            "vîmes",
            "vîtes",
            "virent",
            "verrai",
            "verras",
            "verra",
            "verrons",
            "verrez",
            "verront",
            "verrais",
            "verrait",
            "verrions",
            "verriez",
            "verraient",
            "voie",
            "voies",
            "visse",
            "vît",
        ],
    ),
    (
        "venir",
        &[
            "viens",
            "vient",
            "venons",
            "venez",
            "viennent",
            "venais",
            "venait",
            "venions",
            "veniez",
            "venaient",
            "venant",
            "venu",
            "venue",
            "venus",
            "venues",
            "vins",
            "vint",
            "vînmes",
            "vîntes",
            "vinrent",
            "viendrai",
            "viendras",
            "viendra",
            "viendrons",
            "viendrez",
            "viendront",
            "viendrais",
            "viendrait",
            "viendrions",
            "viendriez",
            "viendraient",
            "vienne",
            "viennes",
            "vinsse",
            "vînt",
            "vinssent",
        ],
    ),
    (
        "tenir",
        &[
            "tiens",
            "tient",
            "tenons",
            "tenez",
            "tiennent",
            "tenais",
            "tenait",
            "tenions",
            "teniez",
            "tenaient",
            "tenant",
            "tenu",
            "tenue",
            "tenus",
            "tenues",
            "tins",
            "tint",
            "tînmes",
            "tîntes",
            "tinrent",
            "tiendrai",
            "tiendras",
            "tiendra",
            "tiendrons",
            "tiendrez",
            "tiendront",
            "tiendrais",
            "tiendrait",
            "tiendrions",
            "tiendriez",
            "tiendraient",
            "tienne",
            "tiennes",
            "tinsse",
            "tînt",
            "tinssent",
        ],
    ),
    (
        "prendre",
        &[
            "prends",
            "prend",
            "prenons",
            "prenez",
            "prennent",
            "prenais",
            "prenait",
            "prenions",
            "preniez",
            "prenaient",
            "prenant",
            "pris",
            "prise",
            "prises",
            "prit",
            "prîmes",
            "prîtes",
            "prirent",
            "prenne",
            "prennes",
            "prisse",
            "prît",
            "prissent",
        ],
    ),
    (
        "mettre",
        &[
            "mets", "met", "mettons", "mettez", "mettent", "mettais", "mettait", "mettant", "mis",
            "mise", "mises", "mit", "mîmes", "mîtes", "mirent", "misse", "mît", "missent",
        ],
    ),
    (
        "lire",
        &[
            "lis", "lit", "lisons", "lisez", "lisent", "lisais", "lisait", "lisant", "lu", "lue",
            "lus", "lues", "lut", "lûmes", "lûtes", "lurent", "lût",
        ],
    ),
    (
        "boire",
        &[
            "bois", "boit", "buvons", "buvez", "boivent", "buvais", "buvait", "buvant", "bu",
            "bue", "bus", "bues", "but", "bûmes", "bûtes", "burent", "boive", "boives", "bût",
        ],
    ),
    (
        "croire",
        &[
            "crois", "croit", "croyons", "croyez", "croient", "croyais", "croyait", "croyant",
            "cru", "crue", "crus", "crues", "crut", "crûmes", "crûtes", "crurent", "croie",
            "croies", "crût",
        ],
    ),
    (
        "vivre",
        &[
            "vis",
            "vit",
            "vivons",
            "vivez",
            "vivent",
            "vivais",
            "vivait",
            "vivant",
            "vécu",
            "vécue",
            "vécus",
            "vécues",
            "vécut",
            "vécûmes",
            "vécûtes",
            "vécurent",
            "vécût",
        ],
    ),
    (
        "naître",
        &[
            "nais",
            "naît",
            "naissons",
            "naissez",
            "naissent",
            "naissais",
            "naissait",
            "naissant",
            "né",
            "née",
            "nés",
            "nées",
            "naquis",
            "naquit",
            "naquîmes",
            "naquîtes",
            "naquirent",
            "naquît",
        ],
    ),
    (
        "mourir",
        &[
            "meurs",
            "meurt",
            "mourons",
            "mourez",
            "meurent",
            "mourais",
            "mourait",
            "mourant",
            "mort",
            "morte",
            "morts",
            "mortes",
            "mourus",
            "mourut",
            "mourûmes",
            "mourûtes",
            "moururent",
            "mourrai",
            "mourras",
            "mourra",
            "mourrons",
            "mourrez",
            "mourront",
            "mourrais",
            "mourrait",
            "meure",
            "meures",
            "mourût",
        ],
    ),
    (
        "courir",
        &[
            "cours",
            "court",
            "courons",
            "courez",
            "courent",
            "courais",
            "courait",
            "courant",
            "couru",
            "courue",
            "courus",
            "courues",
            "courut",
            "courûmes",
            "courûtes",
            "coururent",
            "courrai",
            "courras",
            "courra",
            "courrons",
            "courrez",
            "courront",
            "courrais",
            "courrait",
            "courût",
        ],
    ),
    (
        "ouvrir",
        &[
            "ouvre", "ouvres", "ouvrent", "ouvert", "ouverte", "ouverts", "ouvertes",
        ],
    ),
    (
        "offrir",
        &[
            "offre", "offres", "offrent", "offert", "offerte", "offerts", "offertes",
        ],
    ),
    (
        "souffrir",
        &[
            "souffre",
            "souffres",
            "souffrent",
            "souffert",
            "soufferte",
            "soufferts",
        ],
    ),
    (
        "couvrir",
        &[
            "couvre",
            "couvres",
            "couvrent",
            "couvert",
            "couverte",
            "couverts",
            "couvertes",
        ],
    ),
    (
        "découvrir",
        &[
            "découvre",
            "découvres",
            "découvrent",
            "découvert",
            "découverte",
            "découverts",
        ],
    ),
    (
        "suivre",
        &[
            "suis",
            "suit",
            "suivons",
            "suivez",
            "suivent",
            "suivais",
            "suivait",
            "suivant",
            "suivi",
            "suivie",
            "suivis",
            "suivies",
            "suivit",
            "suivîmes",
            "suivirent",
        ],
    ),
    (
        "plaire",
        &[
            "plais", "plaît", "plait", "plaisons", "plaisez", "plaisent", "plu", "plus", "plut",
            "plurent", "plût",
        ],
    ),
    (
        "taire",
        &[
            "tais", "tait", "taisons", "taisez", "taisent", "tu", "tue", "tus", "tut", "turent",
        ],
    ),
    (
        "valoir",
        &[
            "vaux", "vaut", "valons", "valez", "valent", "valu", "value", "valus", "valut",
            "valurent", "vaudrai", "vaudra", "vaudrait", "vaille", "vailles", "vaillent",
        ],
    ),
    (
        "falloir",
        &[
            "faut", "fallait", "fallut", "faudra", "faudrait", "faille", "fallût", "fallu",
        ],
    ),
    (
        "pleuvoir",
        &[
            "pleut",
            "pleuvait",
            "plut",
            "pleuvra",
            "pleuvrait",
            "pleuve",
            "plu",
        ],
    ),
    (
        "recevoir",
        &[
            "reçois",
            "reçoit",
            "recevons",
            "recevez",
            "reçoivent",
            "reçu",
            "reçue",
            "reçus",
            "reçues",
            "reçut",
            "reçûmes",
            "reçurent",
            "recevrai",
            "recevra",
            "recevrait",
            "reçoive",
            "reçût",
        ],
    ),
    (
        "apercevoir",
        &[
            "aperçois",
            "aperçoit",
            "aperçoivent",
            "aperçu",
            "aperçue",
            "aperçus",
            "aperçues",
            "aperçut",
            "aperçurent",
            "apercevrai",
            "apercevrait",
            "aperçoive",
        ],
    ),
    (
        "concevoir",
        &[
            "conçois",
            "conçoit",
            "conçoivent",
            "conçu",
            "conçue",
            "conçus",
            "conçut",
            "conçurent",
        ],
    ),
    (
        "décevoir",
        &[
            "déçois",
            "déçoit",
            "déçoivent",
            "déçu",
            "déçue",
            "déçus",
            "déçues",
            "déçut",
        ],
    ),
    (
        "asseoir",
        &[
            "assieds",
            "assied",
            "asseyons",
            "asseyez",
            "asseyent",
            "assois",
            "assoit",
            "assoyons",
            "assoyez",
            "assoient",
            "assis",
            "assise",
            "assises",
            "assit",
            "assîmes",
            "assirent",
            "assiérai",
            "assoirai",
            "asseye",
            "assoie",
            "assît",
        ],
    ),
    (
        "résoudre",
        &[
            "résous",
            "résout",
            "résolvons",
            "résolvez",
            "résolvent",
            "résolu",
            "résolue",
            "résolus",
            "résolues",
            "résolut",
            "résolurent",
        ],
    ),
    (
        "coudre",
        &[
            "couds",
            "coud",
            "cousons",
            "cousez",
            "cousent",
            "cousu",
            "cousue",
            "cousit",
            "cousirent",
        ],
    ),
    (
        "moudre",
        &[
            "mouds", "moud", "moulons", "moulez", "moulent", "moulu", "moulue", "moulut",
        ],
    ),
    (
        "écrire",
        &[
            "écris",
            "écrit",
            "écrivons",
            "écrivez",
            "écrivent",
            "écrivais",
            "écrivait",
            "écrivant",
            "écrite",
            "écrits",
            "écrites",
            "écrivis",
            "écrivit",
            "écrivîmes",
            "écrivirent",
        ],
    ),
    (
        "conduire",
        &[
            "conduis",
            "conduit",
            "conduisons",
            "conduisez",
            "conduisent",
            "conduite",
            "conduits",
            "conduisis",
            "conduisit",
            "conduisîmes",
            "conduisirent",
        ],
    ),
    (
        "produire",
        &[
            "produis",
            "produit",
            "produisons",
            "produisent",
            "produite",
            "produisit",
            "produisirent",
        ],
    ),
    (
        "traduire",
        &[
            "traduis",
            "traduit",
            "traduisons",
            "traduisent",
            "traduite",
            "traduisit",
            "traduisirent",
        ],
    ),
    (
        "détruire",
        &[
            "détruis",
            "détruit",
            "détruisons",
            "détruisent",
            "détruite",
            "détruisit",
            "détruisirent",
        ],
    ),
    (
        "construire",
        &[
            "construis",
            "construit",
            "construisons",
            "construisent",
            "construite",
            "construisit",
        ],
    ),
    (
        "connaître",
        &[
            "connais",
            "connaît",
            "connait",
            "connaissons",
            "connaissez",
            "connaissent",
            "connu",
            "connue",
            "connus",
            "connues",
            "connut",
            "connûmes",
            "connurent",
            "connût",
        ],
    ),
    (
        "paraître",
        &[
            "parais",
            "paraît",
            "parait",
            "paraissons",
            "paraissez",
            "paraissent",
            "paru",
            "parue",
            "parus",
            "parues",
            "parut",
            "parûmes",
            "parurent",
            "parût",
        ],
    ),
    (
        "disparaître",
        &[
            "disparais",
            "disparaît",
            "disparu",
            "disparue",
            "disparus",
            "disparut",
            "disparurent",
        ],
    ),
    (
        "croître",
        &["croîs", "croît", "crû", "crue", "crus", "crût", "crurent"],
    ),
    (
        "craindre",
        &[
            "crains",
            "craint",
            "craignons",
            "craignez",
            "craignent",
            "craignais",
            "craignait",
            "crainte",
            "craints",
            "craignis",
            "craignit",
            "craignîmes",
            "craignirent",
        ],
    ),
    (
        "peindre",
        &[
            "peins",
            "peint",
            "peignons",
            "peignez",
            "peignent",
            "peinte",
            "peints",
            "peignis",
            "peignit",
            "peignirent",
        ],
    ),
    (
        "plaindre",
        &[
            "plains",
            "plaint",
            "plaignons",
            "plaignent",
            "plaignis",
            "plaignit",
            "plaignirent",
        ],
    ),
    (
        "joindre",
        &[
            "joins",
            "joint",
            "joignons",
            "joignent",
            "jointe",
            "joints",
            "joignis",
            "joignit",
            "joignirent",
        ],
    ),
    (
        "atteindre",
        &[
            "atteins",
            "atteint",
            "atteignons",
            "atteignent",
            "atteinte",
            "atteignis",
            "atteignit",
        ],
    ),
    (
        "éteindre",
        &[
            "éteins",
            "éteint",
            "éteignons",
            "éteignent",
            "éteinte",
            "éteignis",
            "éteignit",
        ],
    ),
    (
        "battre",
        &[
            "bats",
            "bat",
            "battu",
            "battue",
            "battus",
            "battit",
            "battirent",
        ],
    ),
    (
        "rompre",
        &["romps", "rompt", "rompu", "rompue", "rompit", "rompirent"],
    ),
    (
        "vaincre",
        &[
            "vaincs",
            "vainc",
            "vainquons",
            "vainquent",
            "vaincu",
            "vaincue",
            "vainquit",
        ],
    ),
    (
        "conclure",
        &["conclus", "conclut", "conclu", "conclue", "conclurent"],
    ),
    (
        "rire",
        &[
            "ris", "rit", "rions", "riez", "rient", "ri", "rîmes", "rirent",
        ],
    ),
    (
        "sourire",
        &[
            "souris",
            "sourit",
            "sourions",
            "sourient",
            "souri",
            "sourirent",
        ],
    ),
    (
        "fuir",
        &[
            "fuis", "fuit", "fuyons", "fuyez", "fuient", "fuyais", "fuyait", "fui", "fuirent",
        ],
    ),
    (
        "haïr",
        &[
            "hais",
            "hait",
            "haïssons",
            "haïssent",
            "haï",
            "haït",
            "haïrent",
        ],
    ),
    (
        "cueillir",
        &[
            "cueille",
            "cueilles",
            "cueillent",
            "cueillerai",
            "cueillera",
            "cueilli",
        ],
    ),
    (
        "envoyer",
        &[
            "envoie",
            "envoies",
            "envoient",
            "enverrai",
            "enverras",
            "enverra",
            "enverrons",
            "enverrez",
            "enverront",
            "enverrais",
            "enverrait",
        ],
    ),
    (
        "acquérir",
        &[
            "acquiers",
            "acquiert",
            "acquièrent",
            "acquis",
            "acquise",
            "acquises",
            "acquit",
            "acquirent",
            "acquerrai",
            "acquerra",
        ],
    ),
    ("dormir", &["dors", "dort", "dormi", "dormit", "dormirent"]),
    (
        "partir",
        &[
            "pars",
            "part",
            "parti",
            "partie",
            "partis",
            "parties",
            "partit",
            "partirent",
        ],
    ),
    (
        "sortir",
        &[
            "sors",
            "sort",
            "sorti",
            "sortie",
            "sortis",
            "sorties",
            "sortit",
            "sortirent",
        ],
    ),
    (
        "sentir",
        &[
            "sens",
            "sent",
            "senti",
            "sentie",
            "sentis",
            "sentit",
            "sentirent",
        ],
    ),
    (
        "servir",
        &[
            "sers",
            "sert",
            "servi",
            "servie",
            "servis",
            "servit",
            "servirent",
        ],
    ),
    ("mentir", &["mens", "ment", "menti", "mentit", "mentirent"]),
    ("fuir", &["fuis", "fuit", "fuyait", "fuirent"]),
    (
        "vêtir",
        &["vêts", "vêt", "vêtu", "vêtue", "vêtus", "vêtues"],
    ),
    ("bouillir", &["bous", "bout", "bouilli", "bouillit"]),
    (
        "mouvoir",
        &[
            "meus", "meut", "meuvent", "mû", "mue", "mus", "mut", "murent",
        ],
    ),
    (
        "émouvoir",
        &[
            "émeus",
            "émeut",
            "émeuvent",
            "ému",
            "émue",
            "émus",
            "émues",
            "émut",
        ],
    ),
    (
        "suffire",
        &[
            "suffis",
            "suffit",
            "suffisons",
            "suffisent",
            "suffi",
            "suffirent",
        ],
    ),
    (
        "cuire",
        &[
            "cuis",
            "cuit",
            "cuite",
            "cuits",
            "cuisons",
            "cuisit",
            "cuisirent",
        ],
    ),
    ("luire", &["luis", "luit", "luisons", "luisent", "lui"]),
    (
        "nuire",
        &["nuis", "nuit", "nuisons", "nuisent", "nui", "nuisit"],
    ),
    ("clore", &["clos", "clôt", "close", "closes"]),
    ("traire", &["trais", "trait", "traite", "trayons"]),
];

/// Irregular French nouns & adjectives: `(inflected, lemma, pos_mask)`.
const IRREGULAR_NOUN_ADJ: &[(&str, &str, u16)] = &[
    ("yeux", "œil", pos::NOUN),
    ("cieux", "ciel", pos::NOUN),
    ("aïeux", "aïeul", pos::NOUN),
    ("travaux", "travail", pos::NOUN),
    ("vitraux", "vitrail", pos::NOUN),
    ("baux", "bail", pos::NOUN),
    ("coraux", "corail", pos::NOUN),
    ("émaux", "émail", pos::NOUN),
    ("soupiraux", "soupirail", pos::NOUN),
    ("messieurs", "monsieur", pos::NOUN),
    ("mesdames", "madame", pos::NOUN),
    ("mesdemoiselles", "mademoiselle", pos::NOUN),
    ("beaux", "beau", pos::ADJ),
    ("bel", "beau", pos::ADJ),
    ("belle", "beau", pos::ADJ),
    ("belles", "beau", pos::ADJ),
    ("nouveaux", "nouveau", pos::ADJ),
    ("nouvel", "nouveau", pos::ADJ),
    ("nouvelle", "nouveau", pos::ADJ),
    ("nouvelles", "nouveau", pos::ADJ),
    ("vieil", "vieux", pos::ADJ),
    ("vieille", "vieux", pos::ADJ),
    ("vieilles", "vieux", pos::ADJ),
    ("fol", "fou", pos::ADJ),
    ("folle", "fou", pos::ADJ),
    ("folles", "fou", pos::ADJ),
    ("mol", "mou", pos::ADJ),
    ("molle", "mou", pos::ADJ),
    ("molles", "mou", pos::ADJ),
    ("blanche", "blanc", pos::ADJ),
    ("blanches", "blanc", pos::ADJ),
    ("franche", "franc", pos::ADJ),
    ("franches", "franc", pos::ADJ),
    ("fraîche", "frais", pos::ADJ),
    ("fraîches", "frais", pos::ADJ),
    ("sèche", "sec", pos::ADJ),
    ("sèches", "sec", pos::ADJ),
    ("douce", "doux", pos::ADJ),
    ("douces", "doux", pos::ADJ),
    ("fausse", "faux", pos::ADJ),
    ("fausses", "faux", pos::ADJ),
    ("rousse", "roux", pos::ADJ),
    ("rousses", "roux", pos::ADJ),
    ("basse", "bas", pos::ADJ),
    ("basses", "bas", pos::ADJ),
    ("grosse", "gros", pos::ADJ),
    ("grosses", "gros", pos::ADJ),
    ("épaisse", "épais", pos::ADJ),
    ("épaisses", "épais", pos::ADJ),
    ("sotte", "sot", pos::ADJ),
    ("sottes", "sot", pos::ADJ),
    ("gentille", "gentil", pos::ADJ),
    ("gentilles", "gentil", pos::ADJ),
    ("favorite", "favori", pos::ADJ),
    ("favorites", "favori", pos::ADJ),
    ("longue", "long", pos::ADJ),
    ("longues", "long", pos::ADJ),
    ("publique", "public", pos::ADJ),
    ("publiques", "public", pos::ADJ),
    ("grecque", "grec", pos::ADJ),
    ("grecques", "grec", pos::ADJ),
    ("turque", "turc", pos::ADJ),
    ("turques", "turc", pos::ADJ),
    ("aiguë", "aigu", pos::ADJ),
    ("aiguës", "aigu", pos::ADJ),
    ("meilleur", "bon", pos::ADJ),
    ("meilleure", "bon", pos::ADJ),
    ("meilleurs", "bon", pos::ADJ),
    ("meilleures", "bon", pos::ADJ),
    ("mieux", "bien", pos::ADV),
    ("pire", "mauvais", pos::ADJ),
    ("pires", "mauvais", pos::ADJ),
    ("moindre", "petit", pos::ADJ),
    ("moindres", "petit", pos::ADJ),
    ("tous", "tout", pos::DET | pos::PRON),
    ("toute", "tout", pos::DET | pos::PRON),
    ("toutes", "tout", pos::DET | pos::PRON),
    ("ceux", "celui", pos::PRON),
    ("celle", "celui", pos::PRON),
    ("celles", "celui", pos::PRON),
    ("cet", "ce", pos::DET),
    ("cette", "ce", pos::DET),
    ("ces", "ce", pos::DET),
    ("ma", "mon", pos::DET),
    ("mes", "mon", pos::DET),
    ("ta", "ton", pos::DET),
    ("tes", "ton", pos::DET),
    ("sa", "son", pos::DET),
    ("ses", "son", pos::DET),
    ("nos", "notre", pos::DET),
    ("vos", "votre", pos::DET),
    ("leurs", "leur", pos::DET),
];

/// Unaccented French uppercase/initial fallback pairs (`Etat`→`État`, `Ca`→`Ça`, `A`→`À`).
const UNACCENTED_FALLBACKS: &[(&str, &str)] = &[
    ("a", "à"),
    ("ca", "ça"),
    ("ou", "où"),
    ("etat", "état"),
    ("etats", "états"),
    ("etre", "être"),
    ("ete", "été"),
    ("ecole", "école"),
    ("eglise", "église"),
    ("epoque", "époque"),
    ("etude", "étude"),
    ("evidemment", "évidemment"),
    ("egalement", "également"),
    ("ecrire", "écrire"),
    ("ecoute", "écoute"),
    ("age", "âge"),
    ("ame", "âme"),
    ("ile", "île"),
    ("oeil", "œil"),
    ("oeuvre", "œuvre"),
    ("oeuvres", "œuvres"),
    ("coeur", "cœur"),
    ("coeurs", "cœurs"),
    ("soeur", "sœur"),
    ("soeurs", "sœurs"),
    ("voeu", "vœu"),
    ("voeux", "vœux"),
    ("boeuf", "bœuf"),
    ("oeuf", "œuf"),
    ("oeufs", "œufs"),
    ("noeud", "nœud"),
    ("moeurs", "mœurs"),
];

fn irregular_verb_map() -> &'static HashMap<&'static str, Vec<&'static str>> {
    static MAP: OnceLock<HashMap<&'static str, Vec<&'static str>>> = OnceLock::new();
    MAP.get_or_init(|| {
        let mut m: HashMap<&'static str, Vec<&'static str>> = HashMap::new();
        for &(inf, forms) in IRREGULAR_VERBS {
            for &f in forms {
                let entry = m.entry(f).or_default();
                if !entry.contains(&inf) {
                    entry.push(inf);
                }
            }
        }
        m
    })
}

fn lookup_irregular_verb(word: &str, out: &mut Vec<Candidate>) {
    let vmap = irregular_verb_map();
    if let Some(infs) = vmap.get(word) {
        for &inf in infs {
            if inf != word {
                out.push(Candidate::new(inf, "irregular verb", pos::VERB));
            }
        }
    }
    // Prefix projection (`comprit`→`comprendre`, `revint`→`revenir`, `défit`→`défaire`, `soutint`→`soutenir`)
    for &pref in VERB_PREFIXES {
        if let Some(rest) = word.strip_prefix(pref)
            && rest.chars().count() >= 2
            && let Some(infs) = vmap.get(rest)
        {
            for &inf in infs {
                out.push(Candidate::new(
                    format!("{pref}{inf}"),
                    "irregular verb",
                    pos::VERB,
                ));
            }
        }
    }
}

/// Deinflect Group 1 (-er), Group 2 (-ir/-iss-), and Group 3 (-re/-ir/-oir) verbs.
fn deinflect_verbs(word: &str, out: &mut Vec<Candidate>) {
    if word.chars().count() < 2 {
        return;
    }

    lookup_irregular_verb(word, out);

    // Group 1 (-er) endings (longest first)
    const ER_ENDINGS: &[(&str, &str)] = &[
        ("eraient", "conditional"),
        ("erions", "conditional"),
        ("eriez", "conditional"),
        ("erais", "conditional"),
        ("erait", "conditional"),
        ("erons", "future"),
        ("eront", "future"),
        ("erai", "future"),
        ("eras", "future"),
        ("erez", "future"),
        ("era", "future"),
        ("assions", "imp. subj."),
        ("assiez", "imp. subj."),
        ("assent", "imp. subj."),
        ("asses", "imp. subj."),
        ("asse", "imp. subj."),
        ("èrent", "passé simple"),
        ("âmes", "passé simple"),
        ("âtes", "passé simple"),
        ("aient", "imperfect"),
        ("ions", "imperfect"),
        ("iez", "imperfect"),
        ("ais", "imperfect"),
        ("ait", "imperfect"),
        ("ant", "present participle"),
        ("ons", "present"),
        ("ent", "present"),
        ("ées", "past participle"),
        ("ée", "past participle"),
        ("és", "past participle"),
        ("es", "present"),
        ("ez", "present"),
        ("ai", "passé simple"),
        ("as", "passé simple"),
        ("ât", "imp. subj."),
        ("é", "past participle"),
        ("e", "present"),
        ("a", "passé simple"),
    ];
    for &(suf, trace) in ER_ENDINGS {
        if let Some(stem) = word.strip_suffix(suf)
            && stem.chars().count() >= 2
        {
            // `-ger` spelling change (`mangeons`→`manger`, `mangeait`→`manger`, `mangea`→`manger`)
            if let Some(gstem) = stem.strip_suffix("ge")
                && !gstem.is_empty()
                && matches!(
                    suf,
                    "ons"
                        | "ais"
                        | "ait"
                        | "aient"
                        | "a"
                        | "as"
                        | "ai"
                        | "âmes"
                        | "âtes"
                        | "ant"
                        | "asse"
                        | "asses"
                        | "ât"
                        | "assions"
                        | "assiez"
                        | "assent"
                )
            {
                out.push(Candidate::new(format!("{gstem}ger"), trace, pos::VERB));
            }
            // `-cer` spelling change (`commençons`→`commencer`, `commença`→`commencer`)
            if let Some(cstem) = stem.strip_suffix('ç')
                && !cstem.is_empty()
            {
                out.push(Candidate::new(format!("{cstem}cer"), trace, pos::VERB));
            }
            // `-eler` / `-eter` doubling (`appelle`→`appeler`, `jette`→`jeter`, `appellera`→`appeler`)
            if let Some(pre) = stem.strip_suffix("ll")
                && pre.ends_with('e')
            {
                out.push(Candidate::new(format!("{pre}ler"), trace, pos::VERB));
            }
            if let Some(pre) = stem.strip_suffix("tt")
                && pre.ends_with('e')
            {
                out.push(Candidate::new(format!("{pre}ter"), trace, pos::VERB));
            }
            // `-yer` spelling change (`paie`→`payer`, `emploie`→`employer`, `essuie`→`essuyer`)
            if let Some(pre) = stem.strip_suffix('i')
                && pre.ends_with(['a', 'o', 'u'])
            {
                out.push(Candidate::new(format!("{pre}yer"), trace, pos::VERB));
            }
            // `-èC-` → `-eC-` / `-éC-` stem alternation (`achète`→`acheter`, `cède`→`céder`, `lève`→`lever`, `espère`→`espérer`)
            if let Some(pos_e) = stem.rfind('è') {
                let mut s_e = String::with_capacity(stem.len());
                s_e.push_str(&stem[..pos_e]);
                s_e.push('e');
                s_e.push_str(&stem[pos_e + 'è'.len_utf8()..]);
                out.push(Candidate::new(format!("{s_e}er"), trace, pos::VERB));

                let mut s_ac = String::with_capacity(stem.len());
                s_ac.push_str(&stem[..pos_e]);
                s_ac.push('é');
                s_ac.push_str(&stem[pos_e + 'è'.len_utf8()..]);
                out.push(Candidate::new(format!("{s_ac}er"), trace, pos::VERB));
            }

            out.push(Candidate::new(format!("{stem}er"), trace, pos::VERB));
        }
    }

    // Group 2 (-ir / -iss-) endings
    const IR_ENDINGS: &[(&str, &str)] = &[
        ("issaient", "imperfect"),
        ("issions", "imperfect"),
        ("issiez", "imperfect"),
        ("issent", "present"),
        ("issons", "present"),
        ("issez", "present"),
        ("issais", "imperfect"),
        ("issait", "imperfect"),
        ("issant", "present participle"),
        ("iraient", "conditional"),
        ("irions", "conditional"),
        ("iriez", "conditional"),
        ("irais", "conditional"),
        ("irait", "conditional"),
        ("irons", "future"),
        ("iront", "future"),
        ("irai", "future"),
        ("iras", "future"),
        ("irez", "future"),
        ("ira", "future"),
        ("irent", "passé simple"),
        ("îmes", "passé simple"),
        ("îtes", "passé simple"),
        ("isses", "imp. subj."),
        ("isse", "imp. subj."),
        ("ît", "imp. subj."),
        ("ies", "past participle"),
        ("ie", "past participle"),
        ("is", "verb"),
        ("it", "verb"),
        ("i", "past participle"),
    ];
    for &(suf, trace) in IR_ENDINGS {
        if let Some(stem) = word.strip_suffix(suf)
            && stem.chars().count() >= 2
        {
            out.push(Candidate::new(format!("{stem}ir"), trace, pos::VERB));
        }
    }

    // `-tenir` / `-venir` imparfait du subjonctif & passé simple (`retinsses`→`retenir`, `devînt`→`devenir`)
    for &(suf, trace) in &[
        ("inssions", "imp. subj."),
        ("inssiez", "imp. subj."),
        ("inssent", "imp. subj."),
        ("insses", "imp. subj."),
        ("insse", "imp. subj."),
        ("înmes", "passé simple"),
        ("întes", "passé simple"),
        ("inrent", "passé simple"),
        ("înt", "imp. subj."),
    ] {
        if let Some(stem) = word.strip_suffix(suf)
            && (stem.ends_with('t') || stem.ends_with('v'))
        {
            out.push(Candidate::new(format!("{stem}enir"), trace, pos::VERB));
        }
    }

    // `-aindre` / `-eindre` / `-oindre` verbs (`conjoignes`→`conjoindre`, `peignit`→`peindre`, `craindrai`→`craindre`)
    for &(suf, trace) in &[
        ("gnissions", "imp. subj."),
        ("gnissiez", "imp. subj."),
        ("gnissent", "imp. subj."),
        ("gnisses", "imp. subj."),
        ("gnisse", "imp. subj."),
        ("gnîmes", "passé simple"),
        ("gnîtes", "passé simple"),
        ("gnirent", "passé simple"),
        ("gnît", "imp. subj."),
        ("gnaient", "imperfect"),
        ("gnions", "imperfect"),
        ("gniez", "imperfect"),
        ("gnais", "imperfect"),
        ("gnait", "imperfect"),
        ("gnant", "present participle"),
        ("gnons", "present"),
        ("gnez", "present"),
        ("gnent", "present"),
        ("gnes", "subjunctive"),
        ("gne", "subjunctive"),
        ("gnis", "passé simple"),
        ("gnit", "passé simple"),
    ] {
        if let Some(stem) = word.strip_suffix(suf)
            && (stem.ends_with("ai") || stem.ends_with("ei") || stem.ends_with("oi"))
        {
            out.push(Candidate::new(format!("{stem}ndre"), trace, pos::VERB));
        }
    }

    // Group 3 (-re) regular & productive subclass endings (`vendait`→`vendre`, `répondit`→`répondre`,
    // `conduisit`→`conduire`, `peignit`→`peindre`, `rejoignit`→`rejoindre`, `reconnut`→`reconnaître`)
    const RE_ENDINGS: &[(&str, &str)] = &[
        ("raient", "conditional"),
        ("rions", "conditional"),
        ("riez", "conditional"),
        ("rais", "conditional"),
        ("rait", "conditional"),
        ("rons", "future"),
        ("ront", "future"),
        ("rai", "future"),
        ("ras", "future"),
        ("rez", "future"),
        ("ra", "future"),
        ("aient", "imperfect"),
        ("ions", "imperfect"),
        ("iez", "imperfect"),
        ("ais", "imperfect"),
        ("ait", "imperfect"),
        ("ant", "present participle"),
        ("ons", "present"),
        ("ez", "present"),
        ("ent", "present"),
        ("irent", "passé simple"),
        ("îmes", "passé simple"),
        ("îtes", "passé simple"),
        ("ues", "past participle"),
        ("ue", "past participle"),
        ("us", "past participle"),
        ("u", "past participle"),
        ("is", "passé simple"),
        ("it", "passé simple"),
        ("s", "present"),
        ("t", "present"),
        ("e", "subjunctive"),
    ];
    for &(suf, trace) in RE_ENDINGS {
        // No infinitive ends in -are or -ere: `regardait` is not `regardare`.
        if let Some(stem) = word.strip_suffix(suf)
            && stem.chars().count() >= 2
            && !stem.ends_with(['a', 'e', 'é'])
        {
            out.push(Candidate::new(format!("{stem}re"), trace, pos::VERB));
            // `-gn-` stem → `-ndre` (`craignit`→`craindre`, `peignit`→`peindre`, `rejoignit`→`rejoindre`)
            if let Some(pre) = stem.strip_suffix("gn")
                && pre.chars().count() >= 2
            {
                out.push(Candidate::new(format!("{pre}ndre"), trace, pos::VERB));
            }
            // `-uis-` stem → `-uire` (`conduisit`→`conduire`, `introduisait`→`introduire`)
            if let Some(pre) = stem.strip_suffix("uis")
                && pre.chars().count() >= 1
            {
                out.push(Candidate::new(format!("{pre}uire"), trace, pos::VERB));
            }
            // `-criv-` stem → `-crire` (`décrivit`→`décrire`, `inscrivait`→`inscrire`)
            if let Some(pre) = stem.strip_suffix("criv") {
                out.push(Candidate::new(format!("{pre}crire"), trace, pos::VERB));
            }
        }
    }
    // `-d` 3sg present of `-dre` verbs (`vend`→`vendre`, `répond`→`répondre`, `attend`→`attendre`)
    if word.ends_with('d') && word.chars().count() >= 3 {
        out.push(Candidate::new(format!("{word}re"), "present", pos::VERB));
    }
    // `-aître` / `-oître` passé simple & past participle (`reconnut`→`reconnaître`, `apparut`→`apparaître`)
    for suf in ["urent", "ûmes", "ûtes", "ues", "ut", "us", "ue", "ût", "u"] {
        if let Some(stem) = word.strip_suffix(suf)
            && (stem.ends_with("conn") || stem.ends_with("par"))
        {
            out.push(Candidate::new(format!("{stem}aître"), "verb", pos::VERB));
        }
    }
}

/// Deinflect French nouns & adjectives (gender & plural rules).
fn deinflect_noun_adj(word: &str, out: &mut Vec<Candidate>) {
    if word.chars().count() < 2 {
        return;
    }

    for &(form, lemma, mask) in IRREGULAR_NOUN_ADJ {
        if word == form {
            out.push(Candidate::new(lemma, "irregular", mask));
        }
    }

    // `-aux` → `-al` / `-ail` (`chevaux`→`cheval`, `journaux`→`journal`, `nationaux`→`national`)
    if let Some(stem) = word.strip_suffix("aux")
        && stem.chars().count() >= 2
    {
        out.push(Candidate::new(
            format!("{stem}al"),
            "plural",
            pos::NOUN | pos::ADJ,
        ));
        out.push(Candidate::new(format!("{stem}ail"), "plural", pos::NOUN));
        out.push(Candidate::new(
            format!("{stem}au"),
            "plural",
            pos::NOUN | pos::ADJ,
        ));
    }
    // `-eaux` → `-eau` (`bateaux`→`bateau`, `châteaux`→`château`)
    if let Some(stem) = word.strip_suffix('x')
        && (stem.ends_with("eau") || stem.ends_with("eu") || stem.ends_with("ou"))
    {
        out.push(Candidate::new(stem, "plural", pos::NOUN | pos::ADJ));
    }

    // Strip plural `-s` first so feminine+plural forms (`heureuses`, `actives`, `premières`) work too!
    let mut forms: Vec<(&str, &'static str)> = vec![(word, "")];
    if let Some(no_s) = word.strip_suffix('s')
        && no_s.chars().count() >= 2
    {
        out.push(Candidate::new(no_s, "plural", pos::NOUN | pos::ADJ));
        forms.push((no_s, "plural"));
    }

    for &(f, _) in &forms {
        // `-euse` → `-eux` / `-eur` (`heureuse`→`heureux`, `chanteuse`→`chanteur`)
        if let Some(stem) = f.strip_suffix("euse")
            && stem.chars().count() >= 2
        {
            out.push(Candidate::new(format!("{stem}eux"), "feminine", pos::ADJ));
            out.push(Candidate::new(
                format!("{stem}eur"),
                "feminine",
                pos::NOUN | pos::ADJ,
            ));
        }
        // `-rice` → `-eur` (`actrice`→`acteur`, `directrice`→`directeur`)
        if let Some(stem) = f.strip_suffix("rice")
            && stem.chars().count() >= 2
        {
            out.push(Candidate::new(
                format!("{stem}eur"),
                "feminine",
                pos::NOUN | pos::ADJ,
            ));
        }
        // `-ive` → `-if` (`active`→`actif`, `sportive`→`sportif`)
        if let Some(stem) = f.strip_suffix("ive")
            && stem.chars().count() >= 2
        {
            out.push(Candidate::new(format!("{stem}if"), "feminine", pos::ADJ));
        }
        // `-ère` → `-er` (`première`→`premier`, `légère`→`léger`, `étrangère`→`étranger`)
        if let Some(stem) = f.strip_suffix("ère")
            && stem.chars().count() >= 2
        {
            out.push(Candidate::new(
                format!("{stem}er"),
                "feminine",
                pos::NOUN | pos::ADJ,
            ));
        }
        // Doubled-consonant feminine endings (`cruelle`→`cruel`, `ancienne`→`ancien`, `muette`→`muet`, `bonne`→`bon`)
        for &(fem, masc) in &[
            ("elle", "el"),
            ("enne", "en"),
            ("ette", "et"),
            ("onne", "on"),
            ("asse", "as"),
            ("esse", "es"),
            ("ille", "il"),
        ] {
            if let Some(stem) = f.strip_suffix(fem)
                && stem.chars().count() >= 2
            {
                out.push(Candidate::new(
                    format!("{stem}{masc}"),
                    "feminine",
                    pos::NOUN | pos::ADJ,
                ));
            }
        }
        // Regular feminine `-e` (`grande`→`grand`, `petite`→`petit`, `amie`→`ami`)
        if let Some(stem) = f.strip_suffix('e')
            && stem.chars().count() >= 2
        {
            out.push(Candidate::new(stem, "feminine", pos::NOUN | pos::ADJ));
        }
    }
}

/// Produce all candidate French dictionary lemmas for `surface`, ordered best-first.
pub fn deinflect(surface: &str) -> Vec<Candidate> {
    let norm = normalize_apostrophes(surface.trim());
    let lower = norm.to_lowercase();
    if lower.is_empty() {
        return Vec::new();
    }

    let mut out = Vec::with_capacity(32);

    // 0. Exact lowercase surface first (keeps `aujourd'hui`, `peut-être`, `d'accord` intact!)
    out.push(Candidate::exact(lower.clone()));

    // 1. Standalone elision prefix (`l'`, `d'`, `qu'`, `j'`, `s'`, …)
    for &(pref, lemmas) in ELISION_PREFIXES {
        if lower == pref {
            for &l in lemmas {
                out.push(Candidate::new(l, "elision", pos::ANY));
            }
        }
    }

    // 2. Elided word (`l'homme` → `homme`, `d'aller` → `aller`, `s'est` → `être`)
    let mut stems_to_analyze = vec![lower.clone()];
    if let Some((_pref, rest)) = split_elision(&lower) {
        out.push(Candidate::new(rest.clone(), "elision", pos::ANY));
        stems_to_analyze.push(rest);
    }

    // 3. Hyphenated enclitics & inversion (`dit-il` → `dit`, `parle-t-elle` → `parle`, `va-t'en` → `va`)
    let extra_enclitics: Vec<String> = stems_to_analyze
        .iter()
        .filter_map(|s| strip_enclitics(s))
        .collect();
    for stem in extra_enclitics {
        out.push(Candidate::new(stem.clone(), "enclitic", pos::VERB));
        stems_to_analyze.push(stem);
    }

    // 4. Preposition-article contractions (`du`, `des`, `au`, `aux`)
    for &(form, lemmas) in PREP_CONTRACTIONS {
        if lower == form {
            for &l in lemmas {
                out.push(Candidate::new(l, "contraction", pos::PREP | pos::DET));
            }
        }
    }

    // 5. Verbs, nouns, and adjectives on all normalized stems
    for stem in &stems_to_analyze {
        deinflect_verbs(stem, &mut out);
        deinflect_noun_adj(stem, &mut out);
    }

    // 6. Orthographic fallbacks: `oe`↔`œ`, `ae`↔`æ`, unaccented uppercase (`Etat`→`État`, `Ca`→`Ça`)
    for &(plain, accented) in UNACCENTED_FALLBACKS {
        if lower == plain {
            out.push(Candidate::fallback(accented, "accent/ligature", pos::ANY));
        }
    }
    if lower.contains("oe") {
        let lig = lower.replace("oe", "œ");
        out.push(Candidate::fallback(lig.clone(), "ligature", pos::ANY));
        let mut sub = Vec::new();
        deinflect_noun_adj(&lig, &mut sub);
        for mut c in sub {
            c.fallback = true;
            out.push(c);
        }
    } else if lower.contains('œ') {
        out.push(Candidate::fallback(
            lower.replace('œ', "oe"),
            "ligature",
            pos::ANY,
        ));
    }

    dedup_candidates(out, false)
}

/// Negation second particles paired with `ne` / `n'`.
const NEGATION_PARTICLES: &[&str] = &[
    "pas", "plus", "jamais", "rien", "guère", "point", "aucun", "aucune", "personne",
];

/// Reflexive pronouns that can precede a French verb (possibly separated by `est`/`était`/`s'est`).
const REFLEXIVE_PRONS: &[&str] = &["se", "s'", "me", "m'", "te", "t'", "nous", "vous"];

/// Detect French discontinuous negation (`ne … pas/guère/jamais/plus/rien`) or reflexive
/// verb expressions (`Il **se rendit compte**` → `se rendre compte`, `Elle **s'est assise**` → `s'asseoir`).
pub fn find_fr_discontinuous(
    sentence: &str,
    hovered_span: Range<usize>,
    exists_headword: impl Fn(&str) -> bool,
) -> Option<FrDiscontinuousMatch> {
    let spans = tokenize_latin_spans(sentence);
    let idx = spans
        .iter()
        .position(|r| r.start <= hovered_span.start && hovered_span.start < r.end)?;

    let tok_raw = &sentence[spans[idx].clone()];
    let tok_norm = normalize_apostrophes(tok_raw).to_lowercase();

    // Case 1: Reflexive `s'est <participle>` or `se <verb>` (e.g. `s'est assise` → `s'asseoir`, `se rendit` → `se rendre`)
    // Check if current token is a verb preceded within 1..=2 tokens by a reflexive pronoun (`se`, `s'`, `me`, `te`, ...).
    let verb_cands: Vec<Candidate> = deinflect(&tok_norm)
        .into_iter()
        .filter(|c| c.pos_mask & pos::VERB != 0 && !c.fallback)
        .collect();
    if !verb_cands.is_empty() && idx > 0 {
        let lo = idx.saturating_sub(2);
        for ri in (lo..idx).rev() {
            let prev = normalize_apostrophes(&sentence[spans[ri].clone()]).to_lowercase();
            let is_refl = REFLEXIVE_PRONS.contains(&prev.as_str())
                || prev.starts_with("s'")
                || prev.starts_with("m'")
                || prev.starts_with("t'");
            if !is_refl {
                continue;
            }
            for vc in &verb_cands {
                let starts_vowel = vc.text.chars().next().is_some_and(|c| {
                    matches!(
                        c,
                        'a' | 'e' | 'i' | 'o' | 'u' | 'y' | 'h' | 'é' | 'è' | 'ê' | 'à' | 'î' | 'ô'
                    )
                });
                let refl_inf = if starts_vowel {
                    format!("s'{}", vc.text)
                } else {
                    format!("se {}", vc.text)
                };
                // Check 3-word reflexive MWE first (`se rendre compte`, `s'en aller`)
                if idx + 1 < spans.len() {
                    let next_w =
                        normalize_apostrophes(&sentence[spans[idx + 1].clone()]).to_lowercase();
                    let mwe = format!("{refl_inf} {next_w}");
                    if exists_headword(&mwe) {
                        return Some(FrDiscontinuousMatch {
                            lemma: mwe,
                            primary_span: spans[ri].start..spans[idx + 1].end,
                            secondary_span: spans[idx].clone(),
                            trace: format!(
                                "reflexive: {}",
                                &sentence[spans[ri].start..spans[idx + 1].end]
                            ),
                        });
                    }
                }
                if exists_headword(&refl_inf) {
                    return Some(FrDiscontinuousMatch {
                        lemma: refl_inf,
                        primary_span: spans[idx].clone(),
                        secondary_span: spans[ri].clone(),
                        trace: format!("reflexive: {} … {}", &sentence[spans[ri].clone()], tok_raw),
                    });
                }
            }
        }
    }

    // Case 2: Discontinuous negation `ne`/`n'` … `pas`/`plus`/`jamais`/`rien`/`guère`/`point`
    let is_ne = tok_norm == "ne" || tok_norm.starts_with("n'");
    if is_ne {
        let hi = (idx + 5).min(spans.len());
        for pi in (idx + 1)..hi {
            let p = normalize_apostrophes(&sentence[spans[pi].clone()]).to_lowercase();
            if NEGATION_PARTICLES.contains(&p.as_str()) {
                let neg_phrase = format!("ne ... {p}");
                let neg_spaced = format!("ne {p}");
                let lemma = if exists_headword(&neg_phrase) {
                    neg_phrase
                } else if exists_headword(&neg_spaced) {
                    neg_spaced
                } else {
                    continue;
                };
                return Some(FrDiscontinuousMatch {
                    lemma,
                    primary_span: spans[idx].clone(),
                    secondary_span: spans[pi].clone(),
                    trace: format!("negation: {tok_raw} … {}", &sentence[spans[pi].clone()]),
                });
            }
        }
    } else if NEGATION_PARTICLES.contains(&tok_norm.as_str()) {
        let lo = idx.saturating_sub(4);
        for ni in (lo..idx).rev() {
            let n = normalize_apostrophes(&sentence[spans[ni].clone()]).to_lowercase();
            if n == "ne" || n.starts_with("n'") {
                let neg_phrase = format!("ne ... {tok_norm}");
                let neg_spaced = format!("ne {tok_norm}");
                let lemma = if exists_headword(&neg_phrase) {
                    neg_phrase
                } else if exists_headword(&neg_spaced) {
                    neg_spaced
                } else {
                    continue;
                };
                return Some(FrDiscontinuousMatch {
                    lemma,
                    primary_span: spans[ni].clone(),
                    secondary_span: spans[idx].clone(),
                    trace: format!("negation: {} … {tok_raw}", &sentence[spans[ni].clone()]),
                });
            }
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn has(surface: &str, expected: &str) -> bool {
        deinflect(surface).iter().any(|c| c.text == expected)
    }

    #[test]
    fn french_three_groups_spelling_changes_and_literary_tenses() {
        // Group 1 + spelling changes + passé simple + imparfait du subjonctif
        assert!(has("parlèrent", "parler"));
        assert!(has("parlât", "parler"));
        assert!(has("mangeons", "manger"));
        assert!(has("commença", "commencer"));
        assert!(has("appelle", "appeler"));
        assert!(has("achète", "acheter"));
        assert!(has("cède", "céder"));
        assert!(has("paie", "payer"));
        // Group 2
        assert!(has("finissait", "finir"));
        assert!(has("choisirent", "choisir"));
        // Group 3 & irregulars + literary tenses + prefix projection
        assert!(has("fut", "être"));
        assert!(has("fût", "être"));
        assert!(has("eurent", "avoir"));
        assert!(has("eût", "avoir"));
        assert!(has("firent", "faire"));
        assert!(has("pût", "pouvoir"));
        assert!(has("vécut", "vivre"));
        assert!(has("naquit", "naître"));
        assert!(has("mourut", "mourir"));
        assert!(has("conduisit", "conduire"));
        assert!(has("écrivit", "écrire"));
        assert!(has("peignit", "peindre"));
        assert!(has("résolut", "résoudre"));
        assert!(has("assit", "asseoir"));
        assert!(has("comprit", "comprendre"));
        assert!(has("revint", "revenir"));
        assert!(has("défit", "défaire"));
        assert!(has("revit", "revoir"));
        assert!(has("poursuivit", "poursuivre"));
        assert!(has("soutint", "soutenir"));
        assert!(has("permit", "permettre"));
    }

    #[test]
    fn french_elisions_enclitics_contractions_and_gender_plurals() {
        assert!(has("l’homme", "homme"));
        assert!(has("d’aller", "aller"));
        assert_eq!(deinflect("aujourd’hui")[0].text, "aujourd'hui");
        assert!(has("dit-il", "dire"));
        assert!(has("parle-t-elle", "parler"));
        assert!(has("donne-moi", "donner"));
        assert!(has("va-t’en", "aller"));
        assert!(has("du", "de"));
        assert!(has("aux", "à"));
        assert!(has("chevaux", "cheval"));
        assert!(has("travaux", "travail"));
        assert!(has("yeux", "œil"));
        assert!(has("heureuses", "heureux"));
        assert!(has("actives", "actif"));
        assert!(has("premières", "premier"));
        assert!(has("blanches", "blanc"));
        assert!(has("douce", "doux"));
        assert!(has("fraîche", "frais"));
        assert!(has("belles", "beau"));
        assert!(has("vieilles", "vieux"));
        assert!(has("Etat", "état"));
        assert!(has("coeur", "cœur"));
    }

    #[test]
    fn french_reflexive_and_discontinuous_negation() {
        let s1 = "Elle s’est assise près de la fenêtre.";
        let assise = s1.find("assise").unwrap()..s1.find("assise").unwrap() + 6;
        let m1 = find_fr_discontinuous(s1, assise, |w| w == "s'asseoir").expect("reflexive");
        assert_eq!(m1.lemma, "s'asseoir");

        let s2 = "Il se rendit compte de son erreur.";
        let rendit = s2.find("rendit").unwrap()..s2.find("rendit").unwrap() + 6;
        let m2 =
            find_fr_discontinuous(s2, rendit, |w| w == "se rendre compte").expect("reflexive MWE");
        assert_eq!(m2.lemma, "se rendre compte");

        let s3 = "Il ne parle guère de cela.";
        let guere = s3.find("guère").unwrap()..s3.find("guère").unwrap() + "guère".len();
        let m3 = find_fr_discontinuous(s3, guere, |w| w == "ne ... guère").expect("negation");
        assert_eq!(m3.lemma, "ne ... guère");
    }
}
