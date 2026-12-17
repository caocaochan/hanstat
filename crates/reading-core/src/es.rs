//! Clean-room Spanish morphological deinflector: fused single/double enclitic
//! pronouns with orthographic accent restoration (`diciéndoselo` → `decir`,
//! `dímelo` → `decir`, `vámonos` → `ir`/`irse`, `sentaos` → `sentar`), full
//! 3-group conjugation across all moods & tenses (incl. *vos*, *vosotros*,
//! imperfect subjunctive `-ra`/`-se`, and literary future subjunctive `-re`),
//! orthographic & stem-changing ("boot" + preterite sandal) alternations, ~45
//! irregular verb paradigms with automatic prefix projection, irregular
//! participles, noun/adjective plural/gender/apocope/superlative/diminutive
//! & `-mente` rules, accent-tolerant fallback, and reflexive multi-span
//! matching (`se dio cuenta` → `darse cuenta`, `se ha ido` → `irse`).
//!
//! Written strictly from public Spanish reference grammars (RAE *Nueva gramática
//! de la lengua española*; see `docs/european-deinflection-spec.md` §5).

use crate::eu_morph::{
    Candidate, dedup_candidates, normalize_apostrophes, pos, tokenize_latin_spans,
};
use std::collections::HashMap;
use std::ops::Range;
use std::sync::OnceLock;

/// Discontinuous Spanish reflexive/pronominal match (`se dio cuenta` → `darse cuenta`,
/// `se ha ido` → `irse`, `me acuerdo` → `acordarse`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EsDiscontinuousMatch {
    /// Combined dictionary headword, e.g. `"darse cuenta"` or `"irse"`.
    pub lemma: String,
    pub primary_span: Range<usize>,
    pub secondary_span: Range<usize>,
    pub trace: String,
}

/// Contractions and fused prepositional pronouns.
const CONTRACTIONS: &[(&str, &[&str], u16)] = &[
    ("al", &["a", "el"], pos::PREP | pos::DET),
    ("del", &["de", "el"], pos::PREP | pos::DET),
    ("conmigo", &["con", "yo"], pos::PREP | pos::PRON),
    ("contigo", &["con", "tú"], pos::PREP | pos::PRON),
    ("consigo", &["con", "sí"], pos::PREP | pos::PRON),
];

/// Apocopated adjectives, determiners, and closed-class pronoun inflections.
const APOCOPES: &[(&str, &str, u16)] = &[
    ("buen", "bueno", pos::ADJ),
    ("mal", "malo", pos::ADJ),
    ("gran", "grande", pos::ADJ),
    ("primer", "primero", pos::ADJ),
    ("tercer", "tercero", pos::ADJ),
    ("postrer", "postrero", pos::ADJ),
    ("algún", "alguno", pos::DET | pos::ADJ),
    ("ningún", "ninguno", pos::DET | pos::ADJ),
    ("san", "santo", pos::ADJ),
    ("cien", "ciento", pos::ADJ | pos::NOUN),
    ("cualquier", "cualquiera", pos::DET | pos::ADJ),
    ("cualesquier", "cualesquiera", pos::DET | pos::ADJ),
    ("un", "uno", pos::DET),
    ("una", "un", pos::DET),
    ("unos", "un", pos::DET),
    ("unas", "un", pos::DET),
    ("la", "el", pos::DET | pos::PRON),
    ("los", "el", pos::DET | pos::PRON),
    ("las", "el", pos::DET | pos::PRON),
    ("lo", "el", pos::DET | pos::PRON),
    ("esta", "este", pos::DET | pos::PRON),
    ("estos", "este", pos::DET | pos::PRON),
    ("estas", "este", pos::DET | pos::PRON),
    ("esto", "este", pos::PRON),
    ("esa", "ese", pos::DET | pos::PRON),
    ("esos", "ese", pos::DET | pos::PRON),
    ("esas", "ese", pos::DET | pos::PRON),
    ("eso", "ese", pos::PRON),
    ("aquella", "aquel", pos::DET | pos::PRON),
    ("aquellos", "aquel", pos::DET | pos::PRON),
    ("aquellas", "aquel", pos::DET | pos::PRON),
    ("aquello", "aquel", pos::PRON),
    ("ella", "él", pos::PRON),
    ("ellos", "él", pos::PRON),
    ("ellas", "él", pos::PRON),
    ("me", "yo", pos::PRON),
    ("mí", "yo", pos::PRON),
    ("te", "tú", pos::PRON),
    ("ti", "tú", pos::PRON),
    ("le", "él", pos::PRON),
    ("les", "él", pos::PRON),
    ("nos", "nosotros", pos::PRON),
    ("os", "vosotros", pos::PRON),
    ("quiénes", "quién", pos::PRON),
    ("cuáles", "cuál", pos::PRON),
];

/// Irregular comparatives, superlatives, and suppletive adjectives/adverbs.
const IRREG_ADJ: &[(&str, &str, u16)] = &[
    ("mejor", "bueno", pos::ADJ | pos::ADV),
    ("mejor", "bien", pos::ADV),
    ("mejores", "bueno", pos::ADJ),
    ("peor", "malo", pos::ADJ | pos::ADV),
    ("peor", "mal", pos::ADV),
    ("peores", "malo", pos::ADJ),
    ("mayor", "grande", pos::ADJ),
    ("mayores", "grande", pos::ADJ),
    ("menor", "pequeño", pos::ADJ),
    ("menores", "pequeño", pos::ADJ),
    ("óptimo", "bueno", pos::ADJ),
    ("óptima", "bueno", pos::ADJ),
    ("pésimo", "malo", pos::ADJ),
    ("pésima", "malo", pos::ADJ),
    ("máximo", "grande", pos::ADJ),
    ("máxima", "grande", pos::ADJ),
    ("mínimo", "pequeño", pos::ADJ),
    ("mínima", "pequeño", pos::ADJ),
    ("supremo", "alto", pos::ADJ),
    ("ínfimo", "bajo", pos::ADJ),
    ("bonísimo", "bueno", pos::ADJ),
    ("bonísima", "bueno", pos::ADJ),
    ("buenísimo", "bueno", pos::ADJ),
    ("buenísima", "bueno", pos::ADJ),
    ("novísimo", "nuevo", pos::ADJ),
    ("fortísimo", "fuerte", pos::ADJ),
    ("antiquísimo", "antiguo", pos::ADJ),
    ("paupérrimo", "pobre", pos::ADJ),
    ("paupérrima", "pobre", pos::ADJ),
    ("celebérrimo", "célebre", pos::ADJ),
    ("libérrimo", "libre", pos::ADJ),
    ("misérrimo", "mísero", pos::ADJ),
    ("pulquérrimo", "pulcro", pos::ADJ),
    ("acérrimo", "acre", pos::ADJ),
    ("fidelísimo", "fiel", pos::ADJ),
    ("crudelísimo", "cruel", pos::ADJ),
    ("sapientísimo", "sabio", pos::ADJ),
    ("sacratísimo", "sagrado", pos::ADJ),
    ("amicísimo", "amigo", pos::ADJ),
];

/// Irregular past participles (base masculine singular; feminine/plural agreed forms are stripped first).
const IRREG_PARTICIPLES: &[(&str, &str)] = &[
    ("abierto", "abrir"),
    ("cubierto", "cubrir"),
    ("descubierto", "descubrir"),
    ("encubierto", "encubrir"),
    ("recubierto", "recubrir"),
    ("dicho", "decir"),
    ("bendicho", "bendecir"),
    ("maldicho", "maldecir"),
    ("contradicho", "contradecir"),
    ("predicho", "predecir"),
    ("desdicho", "desdecir"),
    ("escrito", "escribir"),
    ("descrito", "describir"),
    ("inscrito", "inscribir"),
    ("prescrito", "prescribir"),
    ("proscrito", "proscribir"),
    ("suscrito", "suscribir"),
    ("transcrito", "transcribir"),
    ("reescrito", "reescribir"),
    ("frito", "freír"),
    ("sofrito", "sofreír"),
    ("refrito", "refreír"),
    ("hecho", "hacer"),
    ("deshecho", "deshacer"),
    ("rehecho", "rehacer"),
    ("satisfecho", "satisfacer"),
    ("impreso", "imprimir"),
    ("muerto", "morir"),
    ("puesto", "poner"),
    ("compuesto", "componer"),
    ("dispuesto", "disponer"),
    ("expuesto", "exponer"),
    ("impuesto", "imponer"),
    ("opuesto", "oponer"),
    ("propuesto", "proponer"),
    ("repuesto", "reponer"),
    ("supuesto", "suponer"),
    ("depuesto", "deponer"),
    ("interpuesto", "interponer"),
    ("pospuesto", "posponer"),
    ("presupuesto", "presuponer"),
    ("sobrepuesto", "sobreponer"),
    ("traspuesto", "trasponer"),
    ("roto", "romper"),
    ("visto", "ver"),
    ("previsto", "prever"),
    ("entrevisto", "entrever"),
    ("revisto", "rever"),
    ("vuelto", "volver"),
    ("devuelto", "devolver"),
    ("envuelto", "envolver"),
    ("revuelto", "revolver"),
    ("desenvuelto", "desenvolver"),
    ("resuelto", "resolver"),
    ("absuelto", "absolver"),
    ("disuelto", "disolver"),
    ("suelto", "soltar"),
    ("provisto", "proveer"),
    ("electo", "elegir"),
    ("confuso", "confundir"),
    ("despierto", "despertar"),
    ("preso", "prender"),
    ("tinto", "teñir"),
    ("bendito", "bendecir"),
    ("maldito", "maldecir"),
];

/// Double enclitic pronoun clusters attached to infinitives, gerunds, and affirmative imperatives.
const DOUBLE_ENCLITICS: &[&str] = &[
    "noslos", "noslas", "noslo", "nosla", "selos", "selas", "melos", "melas", "telos", "telas",
    "oslos", "oslas", "selo", "sela", "melo", "mela", "telo", "tela", "oslo", "osla", "nosle",
    "nosles", "mele", "tele", "sele", "meos", "teos", "seme", "sete", "senos", "seos",
];

/// Single enclitic pronouns attached to infinitives, gerunds, and affirmative imperatives.
const SINGLE_ENCLITICS: &[&str] = &[
    "nos", "los", "las", "les", "me", "te", "se", "lo", "la", "le", "os",
];

/// Productive Spanish verbal prefixes projected onto irregular root paradigms
/// (`detuvo` → `detener`, `supuso` → `suponer`, `deshizo` → `deshacer`, `contradijo` → `contradecir`).
const VERB_PREFIXES: &[&str] = &[
    "contra", "sobre", "entre", "super", "trans", "ante", "auto", "tras", "des", "dis", "com",
    "con", "mal", "man", "per", "pos", "pre", "pro", "sos", "sub", "sus", "son", "re", "de", "ex",
    "im", "in", "ob", "op", "su", "co", "en", "a",
];

/// Core irregular Spanish verb paradigms (`(infinitive, forms)`).
const IRREG_VERBS: &[(&str, &[&str])] = &[
    (
        "ser",
        &[
            "soy",
            "eres",
            "sos",
            "es",
            "somos",
            "sois",
            "son",
            "era",
            "eras",
            "éramos",
            "erais",
            "eran",
            "fui",
            "fuiste",
            "fue",
            "fuimos",
            "fuisteis",
            "fueron",
            "seré",
            "serás",
            "será",
            "seremos",
            "seréis",
            "serán",
            "sería",
            "serías",
            "seríamos",
            "seríais",
            "serían",
            "sea",
            "seas",
            "seamos",
            "seáis",
            "sean",
            "fuera",
            "fueras",
            "fuéramos",
            "fuerais",
            "fueran",
            "fuese",
            "fueses",
            "fuésemos",
            "fueseis",
            "fuesen",
            "fuere",
            "fueres",
            "fuéremos",
            "fuereis",
            "fueren",
            "sé",
            "sed",
            "siendo",
            "sido",
        ],
    ),
    (
        "ir",
        &[
            "voy",
            "vas",
            "va",
            "vamos",
            "vais",
            "van",
            "iba",
            "ibas",
            "íbamos",
            "ibais",
            "iban",
            "fui",
            "fuiste",
            "fue",
            "fuimos",
            "fuisteis",
            "fueron",
            "iré",
            "irás",
            "irá",
            "iremos",
            "iréis",
            "irán",
            "iría",
            "irías",
            "iríamos",
            "iríais",
            "irían",
            "vaya",
            "vayas",
            "vayamos",
            "vayáis",
            "vayan",
            "fuera",
            "fueras",
            "fuéramos",
            "fuerais",
            "fueran",
            "fuese",
            "fueses",
            "fuésemos",
            "fueseis",
            "fuesen",
            "fuere",
            "fueres",
            "fuéremos",
            "fueren",
            "ve",
            "id",
            "yendo",
            "ido",
        ],
    ),
    (
        "estar",
        &[
            "estoy",
            "estás",
            "está",
            "estamos",
            "estáis",
            "están",
            "estuve",
            "estuviste",
            "estuvo",
            "estuvimos",
            "estuvisteis",
            "estuvieron",
            "esté",
            "estés",
            "estemos",
            "estéis",
            "estén",
            "estuviera",
            "estuvieras",
            "estuviéramos",
            "estuvierais",
            "estuvieran",
            "estuviese",
            "estuvieses",
            "estuviésemos",
            "estuvieseis",
            "estuviesen",
            "estuviere",
            "estuvieres",
            "estuvieren",
        ],
    ),
    (
        "haber",
        &[
            "he",
            "has",
            "ha",
            "hay",
            "hemos",
            "habéis",
            "han",
            "hube",
            "hubiste",
            "hubo",
            "hubimos",
            "hubisteis",
            "hubieron",
            "habré",
            "habrás",
            "habrá",
            "habremos",
            "habréis",
            "habrán",
            "habría",
            "habrías",
            "habríamos",
            "habríais",
            "habrían",
            "haya",
            "hayas",
            "hayamos",
            "hayáis",
            "hayan",
            "hubiera",
            "hubieras",
            "hubiéramos",
            "hubierais",
            "hubieran",
            "hubiese",
            "hubieses",
            "hubiésemos",
            "hubieseis",
            "hubiesen",
            "hubiere",
            "hubieres",
            "hubieren",
        ],
    ),
    (
        "tener",
        &[
            "tengo",
            "tienes",
            "tiene",
            "tienen",
            "tuve",
            "tuviste",
            "tuvo",
            "tuvimos",
            "tuvisteis",
            "tuvieron",
            "tendré",
            "tendrás",
            "tendrá",
            "tendremos",
            "tendréis",
            "tendrán",
            "tendría",
            "tendrías",
            "tendríamos",
            "tendríais",
            "tendrían",
            "tenga",
            "tengas",
            "tengamos",
            "tengáis",
            "tengan",
            "tuviera",
            "tuvieras",
            "tuviéramos",
            "tuvierais",
            "tuvieran",
            "tuviese",
            "tuvieses",
            "tuviésemos",
            "tuvieseis",
            "tuviesen",
            "tuviere",
            "tuvieres",
            "tuvieren",
            "ten",
        ],
    ),
    (
        "hacer",
        &[
            "hago",
            "hice",
            "hiciste",
            "hizo",
            "hicimos",
            "hicisteis",
            "hicieron",
            "haré",
            "harás",
            "hará",
            "haremos",
            "haréis",
            "harán",
            "haría",
            "harías",
            "haríamos",
            "haríais",
            "harían",
            "haga",
            "hagas",
            "hagamos",
            "hagáis",
            "hagan",
            "hiciera",
            "hicieras",
            "hiciéramos",
            "hicierais",
            "hicieran",
            "hiciese",
            "hicieses",
            "hiciésemos",
            "hicieseis",
            "hiciesen",
            "hiciere",
            "hicieres",
            "hicieren",
            "haz",
            "hecho",
        ],
    ),
    (
        "decir",
        &[
            "digo",
            "dices",
            "dice",
            "dicen",
            "dije",
            "dijiste",
            "dijo",
            "dijimos",
            "dijisteis",
            "dijeron",
            "diré",
            "dirás",
            "dirá",
            "diremos",
            "diréis",
            "dirán",
            "diría",
            "dirías",
            "diríamos",
            "diríais",
            "dirían",
            "diga",
            "digas",
            "digamos",
            "digáis",
            "digan",
            "dijera",
            "dijeras",
            "dijéramos",
            "dijerais",
            "dijeran",
            "dijese",
            "dijeses",
            "dijésemos",
            "dijeseis",
            "dijesen",
            "dijere",
            "dijeres",
            "dijeren",
            "di",
            "diciendo",
            "dicho",
        ],
    ),
    (
        "poder",
        &[
            "puedo",
            "puedes",
            "puede",
            "pueden",
            "pude",
            "pudiste",
            "pudo",
            "pudimos",
            "pudisteis",
            "pudieron",
            "podré",
            "podrás",
            "podrá",
            "podremos",
            "podréis",
            "podrán",
            "podría",
            "podrías",
            "podríamos",
            "podríais",
            "podrían",
            "pueda",
            "puedas",
            "podamos",
            "podáis",
            "puedan",
            "pudiera",
            "pudieras",
            "pudiéramos",
            "pudierais",
            "pudieran",
            "pudiese",
            "pudieses",
            "pudiésemos",
            "pudieseis",
            "pudiesen",
            "pudiere",
            "pudieres",
            "pudieren",
            "pudiendo",
        ],
    ),
    (
        "poner",
        &[
            "pongo",
            "puse",
            "pusiste",
            "puso",
            "pusimos",
            "pusisteis",
            "pusieron",
            "pondré",
            "pondrás",
            "pondrá",
            "pondremos",
            "pondréis",
            "pondrán",
            "pondría",
            "pondrías",
            "pondríamos",
            "pondríais",
            "pondrían",
            "ponga",
            "pongas",
            "pongamos",
            "pongáis",
            "pongan",
            "pusiera",
            "pusieras",
            "pusiéramos",
            "pusierais",
            "pusieran",
            "pusiese",
            "pusieses",
            "pusiésemos",
            "pusieseis",
            "pusiesen",
            "pusiere",
            "pusieres",
            "pusieren",
            "pon",
            "puesto",
        ],
    ),
    (
        "saber",
        &[
            "sé",
            "supe",
            "supiste",
            "supo",
            "supimos",
            "supisteis",
            "supieron",
            "sabré",
            "sabrás",
            "sabrá",
            "sabremos",
            "sabréis",
            "sabrán",
            "sabría",
            "sabrías",
            "sabríamos",
            "sabríais",
            "sabrían",
            "sepa",
            "sepas",
            "sepamos",
            "sepáis",
            "sepan",
            "supiera",
            "supieras",
            "supiéramos",
            "supierais",
            "supieran",
            "supiese",
            "supieses",
            "supiésemos",
            "supieseis",
            "supiesen",
            "supiere",
            "supieres",
            "supieren",
        ],
    ),
    (
        "querer",
        &[
            "quiero",
            "quieres",
            "quiere",
            "quieren",
            "quise",
            "quisiste",
            "quiso",
            "quisimos",
            "quisisteis",
            "quisieron",
            "querré",
            "querrás",
            "querrá",
            "querremos",
            "querréis",
            "querrán",
            "querría",
            "querrías",
            "querríamos",
            "querríais",
            "querrían",
            "quiera",
            "quieras",
            "queramos",
            "queráis",
            "quieran",
            "quisiera",
            "quisieras",
            "quisiéramos",
            "quisierais",
            "quisieran",
            "quisiese",
            "quisieses",
            "quisiésemos",
            "quisieseis",
            "quisiesen",
            "quisiere",
            "quisieres",
            "quisieren",
        ],
    ),
    (
        "venir",
        &[
            "vengo",
            "vienes",
            "viene",
            "vienen",
            "vine",
            "viniste",
            "vino",
            "vinimos",
            "vinisteis",
            "vinieron",
            "vendré",
            "vendrás",
            "vendrá",
            "vendremos",
            "vendréis",
            "vendrán",
            "vendría",
            "vendrías",
            "vendríamos",
            "vendríais",
            "vendrían",
            "venga",
            "vengas",
            "vengamos",
            "vengáis",
            "vengan",
            "viniera",
            "vinieras",
            "viniéramos",
            "vinierais",
            "vinieran",
            "viniese",
            "vinieses",
            "viniésemos",
            "vinieseis",
            "viniesen",
            "viniere",
            "vinieres",
            "vinieren",
            "ven",
            "viniendo",
        ],
    ),
    (
        "ver",
        &[
            "veo",
            "ves",
            "ve",
            "vemos",
            "veis",
            "ven",
            "veía",
            "veías",
            "veíamos",
            "veíais",
            "veían",
            "vi",
            "viste",
            "vio",
            "vió",
            "vimos",
            "visteis",
            "vieron",
            "vea",
            "veas",
            "veamos",
            "veáis",
            "vean",
            "viera",
            "vieras",
            "viéramos",
            "vierais",
            "vieran",
            "viese",
            "vieses",
            "viésemos",
            "vieseis",
            "viesen",
            "viere",
            "vieres",
            "vieren",
            "visto",
            "viendo",
        ],
    ),
    (
        "dar",
        &[
            "doy",
            "das",
            "da",
            "damos",
            "dais",
            "dan",
            "di",
            "diste",
            "dio",
            "dió",
            "dimos",
            "disteis",
            "dieron",
            "dé",
            "des",
            "demos",
            "deis",
            "den",
            "diera",
            "dieras",
            "diéramos",
            "dierais",
            "dieran",
            "diese",
            "dieses",
            "diésemos",
            "dieseis",
            "diesen",
            "diere",
            "dieres",
            "dieren",
        ],
    ),
    (
        "salir",
        &[
            "salgo",
            "saldré",
            "saldrás",
            "saldrá",
            "saldremos",
            "saldréis",
            "saldrán",
            "saldría",
            "saldrías",
            "saldríamos",
            "saldríais",
            "saldrían",
            "salga",
            "salgas",
            "salgamos",
            "salgáis",
            "salgan",
            "sal",
        ],
    ),
    (
        "valer",
        &[
            "valgo",
            "valdré",
            "valdrás",
            "valdrá",
            "valdremos",
            "valdréis",
            "valdrán",
            "valdría",
            "valdrías",
            "valdríamos",
            "valdríais",
            "valdrían",
            "valga",
            "valgas",
            "valgamos",
            "valgáis",
            "valgan",
        ],
    ),
    (
        "caer",
        &[
            "caigo",
            "caiga",
            "caigas",
            "caigamos",
            "caigáis",
            "caigan",
            "caí",
            "caíste",
            "cayó",
            "caímos",
            "caísteis",
            "cayeron",
            "cayera",
            "cayeras",
            "cayéramos",
            "cayerais",
            "cayeran",
            "cayese",
            "cayeses",
            "cayésemos",
            "cayeseis",
            "cayesen",
            "cayendo",
            "caído",
        ],
    ),
    (
        "traer",
        &[
            "traigo",
            "traiga",
            "traigas",
            "traigamos",
            "traigáis",
            "traigan",
            "traje",
            "trajiste",
            "trajo",
            "trajimos",
            "trajisteis",
            "trajeron",
            "trajera",
            "trajeras",
            "trajéramos",
            "trajerais",
            "trajeran",
            "trajese",
            "trajeses",
            "trajésemos",
            "trajeseis",
            "trajesen",
            "trajere",
            "trajeres",
            "trajeren",
            "trayendo",
            "traído",
        ],
    ),
    (
        "oír",
        &[
            "oigo",
            "oyes",
            "oye",
            "oímos",
            "oís",
            "oyen",
            "oí",
            "oíste",
            "oyó",
            "oísteis",
            "oyeron",
            "oiga",
            "oigas",
            "oigamos",
            "oigáis",
            "oigan",
            "oyera",
            "oyeras",
            "oyéramos",
            "oyerais",
            "oyeran",
            "oyese",
            "oyeses",
            "oyésemos",
            "oyeseis",
            "oyesen",
            "oyendo",
            "oído",
        ],
    ),
    (
        "caber",
        &[
            "quepo",
            "quepa",
            "quepas",
            "quepamos",
            "quepáis",
            "quepan",
            "cupe",
            "cupiste",
            "cupo",
            "cupimos",
            "cupisteis",
            "cupieron",
            "cabré",
            "cabrás",
            "cabrá",
            "cabremos",
            "cabréis",
            "cabrán",
            "cabría",
            "cabrías",
            "cabríamos",
            "cabríais",
            "cabrían",
            "cupiera",
            "cupieras",
            "cupiéramos",
            "cupierais",
            "cupieran",
            "cupiese",
            "cupieses",
            "cupiésemos",
            "cupieseis",
            "cupiesen",
        ],
    ),
    (
        "andar",
        &[
            "anduve",
            "anduviste",
            "anduvo",
            "anduvimos",
            "anduvisteis",
            "anduvieron",
            "anduviera",
            "anduvieras",
            "anduviéramos",
            "anduvierais",
            "anduvieran",
            "anduviese",
            "anduvieses",
            "anduviésemos",
            "anduvieseis",
            "anduviesen",
            "anduviere",
            "anduvieres",
            "anduvieren",
        ],
    ),
    (
        "reír",
        &[
            "río",
            "ríes",
            "ríe",
            "reímos",
            "reís",
            "ríen",
            "reí",
            "reíste",
            "rio",
            "rió",
            "reísteis",
            "rieron",
            "ría",
            "rías",
            "riamos",
            "riáis",
            "rían",
            "riera",
            "rieras",
            "riéramos",
            "rierais",
            "rieran",
            "riese",
            "rieses",
            "riésemos",
            "rieseis",
            "riesen",
            "riendo",
            "reído",
        ],
    ),
    (
        "freír",
        &[
            "frío", "fríes", "fríe", "freímos", "freís", "fríen", "freí", "freíste", "frio",
            "frió", "frieron", "fría", "frías", "friamos", "frían", "friera", "frieran", "friese",
            "friesen", "friendo", "frito", "freído",
        ],
    ),
    (
        "satisfacer",
        &[
            "satisfago",
            "satisfice",
            "satisficiste",
            "satisfizo",
            "satisficimos",
            "satisficieron",
            "satisfaré",
            "satisfarás",
            "satisfará",
            "satisfaremos",
            "satisfarán",
            "satisfaría",
            "satisfarían",
            "satisfaga",
            "satisfagas",
            "satisfagamos",
            "satisfagan",
            "satisficiera",
            "satisficieran",
            "satisficiese",
            "satisficiesen",
            "satisfaz",
            "satisfecho",
        ],
    ),
    (
        "oler",
        &[
            "huelo", "hueles", "huele", "huelen", "huela", "huelas", "huelan",
        ],
    ),
    (
        "errar",
        &[
            "yerro", "yerras", "yerra", "yerran", "yerre", "yerres", "yerren",
        ],
    ),
    (
        "jugar",
        &[
            "juego", "juegas", "juega", "juegan", "juegue", "juegues", "jueguen", "jugué",
            "juguemos", "juguéis",
        ],
    ),
    (
        "asir",
        &["asgo", "asga", "asgas", "asgamos", "asgáis", "asgan"],
    ),
    (
        "yacer",
        &["yazco", "yazgo", "yago", "yazca", "yazga", "yaga", "yaz"],
    ),
    (
        "roer",
        &[
            "roo", "roigo", "royo", "roa", "roiga", "roya", "royó", "royeron", "royendo", "roído",
        ],
    ),
    (
        "erguir",
        &[
            "irgo",
            "yergo",
            "irgues",
            "yergues",
            "irgue",
            "yergue",
            "irguen",
            "yerguen",
            "irguió",
            "irguieron",
            "irguiendo",
            "irga",
            "yerga",
        ],
    ),
    (
        "placer",
        &[
            "plazco",
            "plazca",
            "pluga",
            "plugo",
            "pluguiera",
            "pluguiese",
        ],
    ),
    (
        "adquirir",
        &[
            "adquiero",
            "adquieres",
            "adquiere",
            "adquieren",
            "adquiera",
            "adquieras",
            "adquieran",
        ],
    ),
    (
        "inquirir",
        &[
            "inquiero",
            "inquieres",
            "inquiere",
            "inquieren",
            "inquiera",
            "inquieras",
            "inquieran",
        ],
    ),
    (
        "podrir",
        &[
            "pudro",
            "pudres",
            "pudre",
            "pudren",
            "pudrió",
            "pudrieron",
            "pudriendo",
            "podrido",
        ],
    ),
    (
        "dormir",
        &[
            "duermo",
            "duermes",
            "duerme",
            "duermen",
            "durmió",
            "durmieron",
            "durmiendo",
            "duerma",
            "duermas",
            "durmamos",
            "durmáis",
            "duerman",
            "durmiera",
            "durmieras",
            "durmiéramos",
            "durmieran",
            "durmiese",
            "durmiesen",
        ],
    ),
    (
        "morir",
        &[
            "muero",
            "mueres",
            "muere",
            "mueren",
            "murió",
            "murieron",
            "muriendo",
            "muera",
            "mueras",
            "muramos",
            "muráis",
            "mueran",
            "muriera",
            "murieras",
            "muriéramos",
            "murieran",
            "muriese",
            "muriesen",
            "muerto",
        ],
    ),
];

/// `-ducir` irregular preterite/subjunctive endings (`conduje`→`conducir`, `tradujeron`→`traducir`).
const DUCIR_ENDINGS: &[&str] = &[
    "duje",
    "dujiste",
    "dujo",
    "dujimos",
    "dujisteis",
    "dujeron",
    "dujera",
    "dujeras",
    "dujéramos",
    "dujerais",
    "dujeran",
    "dujese",
    "dujeses",
    "dujésemos",
    "dujeseis",
    "dujesen",
    "dujere",
    "dujeres",
    "dujeren",
];

fn irreg_verb_map() -> &'static HashMap<&'static str, Vec<&'static str>> {
    static MAP: OnceLock<HashMap<&'static str, Vec<&'static str>>> = OnceLock::new();
    MAP.get_or_init(|| {
        let mut m: HashMap<&'static str, Vec<&'static str>> = HashMap::with_capacity(1200);
        for &(inf, forms) in IRREG_VERBS {
            for &f in forms {
                let list = m.entry(f).or_default();
                if !list.contains(&inf) {
                    list.push(inf);
                }
            }
        }
        m
    })
}

/// Remove Spanish acute accents (`áéíóú` → `aeiou`) while preserving `ñ` and `ü`.
pub fn strip_spanish_accents(s: &str) -> String {
    if !s.contains(['á', 'é', 'í', 'ó', 'ú', 'Á', 'É', 'Í', 'Ó', 'Ú']) {
        return s.to_owned();
    }
    s.chars()
        .map(|c| match c {
            'á' => 'a',
            'é' => 'e',
            'í' => 'i',
            'ó' => 'o',
            'ú' => 'u',
            'Á' => 'A',
            'É' => 'E',
            'Í' => 'I',
            'Ó' => 'O',
            'Ú' => 'U',
            _ => c,
        })
        .collect()
}

/// Apply acute accent to the last occurrence of an unaccented vowel (`a/e/i/o/u`) in `s`.
fn accent_last_vowel(s: &str) -> Option<String> {
    let idx = s.rfind(['a', 'e', 'i', 'o', 'u'])?;
    let accented = match s.as_bytes()[idx] {
        b'a' => 'á',
        b'e' => 'é',
        b'i' => 'í',
        b'o' => 'ó',
        b'u' => 'ú',
        _ => return None,
    };
    let mut out = String::with_capacity(s.len() + 2);
    out.push_str(&s[..idx]);
    out.push(accented);
    out.push_str(&s[idx + 1..]);
    Some(out)
}

/// Generate clean-room Spanish dictionary lemma candidates for `surface`.
pub fn deinflect(surface: &str) -> Vec<Candidate> {
    let norm = normalize_apostrophes(surface.trim());
    if norm.is_empty() {
        return Vec::new();
    }
    let lower = norm.to_lowercase();
    let mut out = Vec::with_capacity(28);
    out.push(Candidate::exact(lower.clone()));

    // 1. Contractions (`al`, `del`, `conmigo`, ...)
    for &(form, lemmas, mask) in CONTRACTIONS {
        if lower == form {
            for &l in lemmas {
                out.push(Candidate::new(l, "contraction", mask));
            }
        }
    }

    // 2. Apocopes & irregular adjectives
    for &(form, lemma, mask) in APOCOPES {
        if lower == form {
            out.push(Candidate::new(lemma, "apocope", mask));
        }
    }
    for &(form, lemma, mask) in IRREG_ADJ {
        if lower == form {
            out.push(Candidate::new(lemma, "irregular", mask));
        }
    }

    // 3. Direct verb / participle / noun / adjective deinflection
    deinflect_verb_core(&lower, None, &mut out);
    deinflect_enclitics(&lower, &mut out);
    deinflect_nouns_adjs_advs(&lower, &mut out);

    // 4. Accent-tolerant fallback (strictly fallback = true, ranked below exact)
    let unaccented = strip_spanish_accents(&lower);
    if unaccented != lower {
        out.push(Candidate::fallback(unaccented, "unaccented", pos::ANY));
    } else if norm.chars().next().is_some_and(char::is_uppercase) {
        // Common unaccented uppercase Spanish words (`El`→`él`, `Angel`→`ángel`, `Ultimo`→`último`)
        if let Some(acc) = accent_first_vowel(&lower) {
            out.push(Candidate::fallback(acc, "accented uppercase", pos::ANY));
        }
    }

    dedup_candidates(out, false)
}

fn accent_first_vowel(s: &str) -> Option<String> {
    let (idx, ch) = s
        .char_indices()
        .find(|&(_, c)| matches!(c, 'a' | 'e' | 'i' | 'o' | 'u'))?;
    let accented = match ch {
        'a' => 'á',
        'e' => 'é',
        'i' => 'í',
        'o' => 'ó',
        'u' => 'ú',
        _ => return None,
    };
    let mut out = String::with_capacity(s.len() + 2);
    out.push_str(&s[..idx]);
    out.push(accented);
    out.push_str(&s[idx + ch.len_utf8()..]);
    Some(out)
}

/// Strip single or double enclitic pronouns from infinitives, gerunds, and imperatives,
/// restoring orthographic accents and dropped `-s`/`-d` imperative letters.
fn deinflect_enclitics(lower: &str, out: &mut Vec<Candidate>) {
    if lower.chars().count() < 4 {
        return;
    }

    // Try double enclitics first (`diciéndoselo`, `dímelo`, `decírselo`), then single (`levantarse`, `dime`, `háblame`, `vámonos`, `sentaos`).
    for &clitic in DOUBLE_ENCLITICS.iter().chain(SINGLE_ENCLITICS.iter()) {
        let Some(stem_raw) = lower.strip_suffix(clitic) else {
            continue;
        };
        if stem_raw.chars().count() < 2 {
            continue;
        }
        let stem_no_acc = strip_spanish_accents(stem_raw);
        let mut bases: Vec<String> = Vec::with_capacity(4);
        bases.push(stem_no_acc.clone());
        if stem_raw != stem_no_acc {
            bases.push(stem_raw.to_owned());
        }
        // Imperative `-nos` drops final `-s` (`vámonos` → `vamos`, `sentémonos` → `sentemos`)
        if clitic == "nos" && stem_no_acc.ends_with("mo") {
            bases.push(format!("{stem_no_acc}s"));
        }
        // Vosotros imperative `-os` drops final `-d` (`sentaos` → `sentad`, `idos` → `id`, `poneos` → `poned`, `vestíos` → `vestid`)
        if clitic == "os" && matches!(stem_no_acc.chars().last(), Some('a' | 'e' | 'i')) {
            bases.push(format!("{stem_no_acc}d"));
            // Also directly emit infinitive (`sentaos` → `sentar`, `poneos` → `poner`, `vestíos` → `vestir`)
            let inf = format!("{stem_no_acc}r");
            out.push(Candidate::with_trace(
                inf.clone(),
                vec!["enclitic", "imperative"],
                pos::VERB,
            ));
            out.push(Candidate::with_trace(
                format!("{inf}se"),
                vec!["enclitic", "reflexive"],
                pos::VERB,
            ));
        }

        let is_refl_clitic = clitic == "se"
            || clitic.starts_with("se")
            || clitic == "me"
            || clitic == "te"
            || clitic == "nos"
            || clitic == "os";

        for base in bases {
            // Infinitive + enclitic (`levantarse`, `verlo`, `decírselo`, `oírselo`)
            if (base.ends_with("ar")
                || base.ends_with("er")
                || base.ends_with("ir")
                || base.ends_with("ír"))
                && base.chars().count() >= 2
            {
                if is_refl_clitic {
                    out.push(Candidate::new(format!("{base}se"), "enclitic", pos::VERB));
                }
                out.push(Candidate::new(base.clone(), "enclitic", pos::VERB));
                // Preserve accented `-ír` infinitives (`oírselo` → `oír`, `reírse` → `reír`)
                if base.ends_with("ir") && stem_raw.ends_with("ír") {
                    let accented_inf = format!("{}ír", &base[..base.len() - 2]);
                    out.push(Candidate::new(accented_inf, "enclitic", pos::VERB));
                }
                continue;
            }

            // Gerund + enclitic (`diciéndolo`, `mirándome`, `durmiéndose`) or imperative + enclitic (`dímelo`, `háblame`, `siéntate`)
            let before_len = out.len();
            deinflect_verb_core(&base, Some("enclitic"), out);
            // If reflexive clitic attached, also offer `<inf>se` for the resolved infinitives!
            if is_refl_clitic {
                let added: Vec<String> = out[before_len..]
                    .iter()
                    .filter(|c| {
                        (c.text.ends_with("ar")
                            || c.text.ends_with("er")
                            || c.text.ends_with("ir")
                            || c.text.ends_with("ír"))
                            && !c.text.ends_with("se")
                    })
                    .map(|c| format!("{}se", c.text))
                    .collect();
                for rinf in added {
                    out.push(Candidate::with_trace(
                        rinf,
                        vec!["enclitic", "reflexive"],
                        pos::VERB,
                    ));
                }
            }
        }
    }
}

fn push_verb(
    out: &mut Vec<Candidate>,
    lemma: String,
    extra: Option<&'static str>,
    label: &'static str,
) {
    if lemma.chars().count() < 2 {
        return;
    }
    let trace = match extra {
        Some(e) => vec![e, label],
        None => vec![label],
    };
    out.push(Candidate::with_trace(lemma, trace, pos::VERB));
}

/// Core verb deinflection: irregulars + prefix projection, irregular participles,
/// `-ducir`, regular `-ar`/`-er`/`-ir` endings, orthographic changes, and stem vowel reversals.
fn deinflect_verb_core(lower: &str, extra: Option<&'static str>, out: &mut Vec<Candidate>) {
    let imap = irreg_verb_map();

    // 1. Direct irregular verb table
    if let Some(infs) = imap.get(lower) {
        for &inf in infs {
            push_verb(out, inf.to_owned(), extra, "irregular verb");
        }
    }

    // 2. Prefix projection onto irregular verbs (`detuvo`→`detener`, `supuso`→`suponer`, `deshizo`→`deshacer`, `contradijo`→`contradecir`, `sonrió`→`sonreír`)
    for &pref in VERB_PREFIXES {
        if let Some(rest) = lower.strip_prefix(pref)
            && rest.chars().count() >= 2
        {
            if let Some(infs) = imap.get(rest) {
                for &inf in infs {
                    // Guard against nonsensical prefixes on very short 2-char forms (`a`+`es`→`aser`)
                    if rest.chars().count() == 2 && pref.len() == 1 {
                        continue;
                    }
                    let combined = format!("{pref}{inf}");
                    push_verb(out, combined, extra, "prefixed irregular verb");
                }
            }
            // Also check `-tén`/`-pón`/`-vén`/`-ház`/`-dí` accented prefixed imperatives (`mantén`, `detén`, `dispón`, `deshaz`, `prevén`)
            let rest_no_acc = strip_spanish_accents(rest);
            if rest_no_acc != rest
                && matches!(
                    rest_no_acc.as_str(),
                    "ten" | "pon" | "ven" | "haz" | "di" | "ve" | "sal"
                )
                && let Some(infs) = imap.get(rest_no_acc.as_str())
            {
                for &inf in infs {
                    push_verb(out, format!("{pref}{inf}"), extra, "prefixed imperative");
                }
            }
        }
    }

    // 3. `-ducir` preterite/subjunctive stems (`conduje`, `tradujeron`, `produjera`, `introdujese`)
    for &end in DUCIR_ENDINGS {
        if let Some(stem) = lower.strip_suffix(end)
            && stem.chars().count() >= 2
        {
            push_verb(out, format!("{stem}ducir"), extra, "irregular preterite");
        }
    }

    // 4. Irregular past participles (including feminine/plural agreement `abiertas`→`abrir`, `hechas`→`hacer`)
    let part_base = if let Some(s) = lower.strip_suffix("as") {
        format!("{s}o")
    } else if let Some(s) = lower.strip_suffix("os") {
        format!("{s}o")
    } else if let Some(s) = lower.strip_suffix('a') {
        format!("{s}o")
    } else {
        lower.to_owned()
    };
    for &(part, inf) in IRREG_PARTICIPLES {
        if part_base == part {
            push_verb(out, inf.to_owned(), extra, "past participle");
        }
    }

    // 5. Regular past participles (`-ado/-ada/-ados/-adas`, `-ido/-ida/-idos/-idas`, `-ído/-ída/-ídos/-ídas`)
    for suf in ["ados", "adas", "ado", "ada"] {
        if let Some(stem) = lower.strip_suffix(suf)
            && stem.chars().count() >= 2
        {
            push_verb(out, format!("{stem}ar"), extra, "past participle");
            break;
        }
    }
    for suf in ["idos", "idas", "ido", "ida"] {
        if let Some(stem) = lower.strip_suffix(suf)
            && stem.chars().count() >= 2
        {
            push_verb(out, format!("{stem}er"), extra, "past participle");
            push_verb(out, format!("{stem}ir"), extra, "past participle");
            break;
        }
    }
    for suf in ["ídos", "ídas", "ído", "ída"] {
        if let Some(stem) = lower.strip_suffix(suf)
            && stem.chars().count() >= 2
        {
            push_verb(out, format!("{stem}er"), extra, "past participle");
            push_verb(out, format!("{stem}ir"), extra, "past participle");
            push_verb(out, format!("{stem}ír"), extra, "past participle");
            break;
        }
    }

    // 6. Gerunds (`-ando`, `-iendo`, `-yendo`)
    if let Some(stem) = lower.strip_suffix("ando")
        && stem.chars().count() >= 2
    {
        push_verb(out, format!("{stem}ar"), extra, "gerund");
    }
    if let Some(stem) = lower.strip_suffix("yendo")
        && stem.chars().count() >= 2
    {
        push_verb(out, format!("{stem}ir"), extra, "gerund");
        push_verb(out, format!("{stem}er"), extra, "gerund");
        push_verb(out, format!("{stem}ír"), extra, "gerund");
    } else if let Some(stem) = lower.strip_suffix("iendo")
        && stem.chars().count() >= 2
    {
        emit_er_ir_stem_candidates(stem, extra, "gerund", out);
    }

    // 7. Future & conditional (full infinitive + ending: `hablaré`, `comería`, `vivirán`)
    const FUT_COND: &[&str] = &[
        "íamos", "íais", "emos", "ían", "ías", "ía", "éis", "án", "ás", "á", "é",
    ];
    for &end in FUT_COND {
        if let Some(stem) = lower.strip_suffix(end)
            && (stem.ends_with("ar")
                || stem.ends_with("er")
                || stem.ends_with("ir")
                || stem.ends_with("ír"))
            && stem.chars().count() >= 3
        {
            push_verb(out, stem.to_owned(), extra, "future/cond.");
            break;
        }
    }

    // 8. `-ar` verb endings (present, imperfect, preterite, subjunctive, imperative, vos)
    const AR_ENDINGS: &[(&str, &str)] = &[
        ("ábamos", "imperfect"),
        ("áramos", "imp. subj."),
        ("ásemos", "imp. subj."),
        ("áremos", "fut. subj."),
        ("asteis", "preterite"),
        ("abais", "imperfect"),
        ("arais", "imp. subj."),
        ("aseis", "imp. subj."),
        ("areis", "fut. subj."),
        ("aban", "imperfect"),
        ("abas", "imperfect"),
        ("aron", "preterite"),
        ("aste", "preterite"),
        ("amos", "present"),
        ("emos", "pres. subj."),
        ("aran", "imp. subj."),
        ("aras", "imp. subj."),
        ("asen", "imp. subj."),
        ("ases", "imp. subj."),
        ("aren", "fut. subj."),
        ("ares", "fut. subj."),
        ("aba", "imperfect"),
        ("ara", "imp. subj."),
        ("ase", "imp. subj."),
        ("are", "fut. subj."),
        ("áis", "present"),
        ("éis", "pres. subj."),
        ("an", "present"),
        ("as", "present"),
        ("ás", "present (vos)"),
        ("en", "pres. subj."),
        ("es", "pres. subj."),
        ("ad", "imperative"),
        ("o", "present"),
        ("a", "present"),
        ("á", "imperative (vos)"),
        ("e", "pres. subj."),
        ("é", "preterite"),
        ("ó", "preterite"),
    ];
    for &(end, label) in AR_ENDINGS {
        if let Some(stem) = lower.strip_suffix(end)
            && stem.chars().count() >= 2
        {
            let e_front = end.starts_with(['e', 'é']);
            emit_ar_stem_candidates(stem, e_front, extra, label, out);
        }
    }

    // 9. `-er` / `-ir` verb endings (present, imperfect, preterite, subjunctive, imperative, vos)
    const ER_IR_ENDINGS: &[(&str, &str)] = &[
        ("iéramos", "imp. subj."),
        ("iésemos", "imp. subj."),
        ("iéremos", "fut. subj."),
        ("isteis", "preterite"),
        ("ísteis", "preterite"),
        ("ierais", "imp. subj."),
        ("ieseis", "imp. subj."),
        ("iereis", "fut. subj."),
        ("íamos", "imperfect"),
        ("yeron", "preterite"),
        ("yeran", "imp. subj."),
        ("yeras", "imp. subj."),
        ("yesen", "imp. subj."),
        ("yeses", "imp. subj."),
        ("yéramos", "imp. subj."),
        ("yésemos", "imp. subj."),
        ("ieron", "preterite"),
        ("ieran", "imp. subj."),
        ("ieras", "imp. subj."),
        ("iesen", "imp. subj."),
        ("ieses", "imp. subj."),
        ("ieren", "fut. subj."),
        ("ieres", "fut. subj."),
        ("íais", "imperfect"),
        ("imos", "present"),
        ("ímos", "present"),
        ("emos", "present"),
        ("amos", "pres. subj."),
        ("iste", "preterite"),
        ("íste", "preterite"),
        ("iera", "imp. subj."),
        ("iese", "imp. subj."),
        ("iere", "fut. subj."),
        ("yera", "imp. subj."),
        ("yese", "imp. subj."),
        ("ían", "imperfect"),
        ("ías", "imperfect"),
        ("áis", "pres. subj."),
        ("éis", "present"),
        ("ía", "imperfect"),
        ("ió", "preterite"),
        ("yó", "preterite"),
        ("ís", "present"),
        ("és", "present (vos)"),
        ("en", "present"),
        ("es", "present"),
        ("an", "pres. subj."),
        ("as", "pres. subj."),
        ("ed", "imperative"),
        ("id", "imperative"),
        ("o", "present"),
        ("e", "present"),
        ("é", "imperative (vos)"),
        ("a", "pres. subj."),
        ("í", "preterite"),
        ("ó", "preterite"),
    ];
    for &(end, label) in ER_IR_ENDINGS {
        if let Some(stem) = lower.strip_suffix(end)
            && stem.chars().count() >= 2
        {
            emit_er_ir_stem_candidates(stem, extra, label, out);
        }
    }
}

/// Emit `-ar` infinitive candidates from `stem`, undoing orthographic (`qu→c`, `gu→g`, `c→z`, `gü→gu`)
/// and stem-changing (`ie→e`, `ue→o`/`u`, accent shift `í→i`/`ú→u`) alternations.
fn emit_ar_stem_candidates(
    stem: &str,
    e_front: bool,
    extra: Option<&'static str>,
    label: &'static str,
    out: &mut Vec<Candidate>,
) {
    // Orthographic consonant reversals before `e`/`é`
    if e_front {
        if let Some(s) = stem.strip_suffix("qu") {
            push_verb(out, format!("{s}car"), extra, label);
        } else if let Some(s) = stem.strip_suffix("gu") {
            push_verb(out, format!("{s}gar"), extra, label);
        } else if let Some(s) = stem.strip_suffix("gü") {
            push_verb(out, format!("{s}guar"), extra, label);
        } else if let Some(s) = stem.strip_suffix('c') {
            push_verb(out, format!("{s}zar"), extra, label);
            // Stem change + `-zar` (`comience` → `comenzar`, `empiece` → `empezar`, `almuerce` → `almorzar`)
            for rev in reverse_boot_stem(s) {
                push_verb(out, format!("{rev}zar"), extra, label);
            }
        }
    }

    push_verb(out, format!("{stem}ar"), extra, label);

    // Accent-shift `-iar`/`-uar` (`envío`→`enviar`, `actúo`→`actuar`, `continúa`→`continuar`)
    let unacc = strip_spanish_accents(stem);
    if unacc != stem {
        push_verb(out, format!("{unacc}ar"), extra, label);
    }

    // Boot stem-vowel reversals (`pienso`→`pensar`, `cuenta`→`contar`, `encuentran`→`encontrar`, `juegan`→`jugar`)
    for rev in reverse_boot_stem(stem) {
        push_verb(out, format!("{rev}ar"), extra, label);
        if e_front && let Some(s) = rev.strip_suffix("gu") {
            push_verb(out, format!("{s}gar"), extra, label);
        }
    }
}

/// Emit `-er` / `-ir` infinitive candidates from `stem`, undoing orthographic (`zc→c`, `j→g`,
/// `g→gu`, `z→c`, `uy→u`) and boot/sandal vowel alternations (`ie→e`, `ue→o`, `i→e`, `u→o`).
fn emit_er_ir_stem_candidates(
    stem: &str,
    extra: Option<&'static str>,
    label: &'static str,
    out: &mut Vec<Candidate>,
) {
    // Orthographic consonant changes
    if let Some(s) = stem.strip_suffix("zc") {
        // `conozco`→`conocer`, `parezco`→`parecer`, `traduzco`→`traducir`, `produzco`→`producir`
        push_verb(out, format!("{s}cer"), extra, label);
        push_verb(out, format!("{s}cir"), extra, label);
    }
    if let Some(s) = stem.strip_suffix('j') {
        // `cojo`→`coger`, `dirijo`→`dirigir`, `elijo`→`elegir`, `protejo`→`proteger`
        push_verb(out, format!("{s}ger"), extra, label);
        push_verb(out, format!("{s}gir"), extra, label);
        for rev in reverse_boot_stem(s) {
            push_verb(out, format!("{rev}gir"), extra, label);
        }
    }
    if let Some(s) = stem.strip_suffix('g') {
        // `sigo`→`seguir`, `distingo`→`distinguir`, `consigo`→`conseguir`
        push_verb(out, format!("{s}guir"), extra, label);
        for rev in reverse_boot_stem(s) {
            push_verb(out, format!("{rev}guir"), extra, label);
        }
    }
    if let Some(s) = stem.strip_suffix('z') {
        // `venzo`→`vencer`, `ejerzo`→`ejercer`, `esparzo`→`esparcir`
        push_verb(out, format!("{s}cer"), extra, label);
        push_verb(out, format!("{s}cir"), extra, label);
    }
    if let Some(s) = stem.strip_suffix('c') {
        // `delinco`→`delinquir`
        push_verb(out, format!("{s}quir"), extra, label);
    }
    if let Some(s) = stem.strip_suffix("uy") {
        // `construyo`→`construir`, `incluye`→`incluir`, `huyen`→`huir`
        push_verb(out, format!("{s}uir"), extra, label);
    }

    push_verb(out, format!("{stem}er"), extra, label);
    push_verb(out, format!("{stem}ir"), extra, label);

    // Accent-shift (`reúno`→`reunir`, `prohíbo`→`prohibir`, `sonrío`→`sonreír`)
    let unacc = strip_spanish_accents(stem);
    if unacc != stem {
        push_verb(out, format!("{unacc}er"), extra, label);
        push_verb(out, format!("{unacc}ir"), extra, label);
        if stem.ends_with('í') {
            push_verb(out, format!("{unacc}eír"), extra, label);
        }
    }

    // Boot & sandal stem-vowel reversals (`pido`/`pidió`→`pedir`, `siento`/`sintió`→`sentir`, `vuelvo`→`volver`, `duermo`/`durmió`→`dormir`)
    for rev in reverse_boot_stem(stem) {
        push_verb(out, format!("{rev}er"), extra, label);
        push_verb(out, format!("{rev}ir"), extra, label);
    }
}

/// Reverse Spanish stem-changing diphthongs & vowel raisings on the last stem syllable:
/// `ie`→`e`, `ue`→`o`/`u`, `i`→`e`, `u`→`o`.
fn reverse_boot_stem(stem: &str) -> Vec<String> {
    let mut res = Vec::with_capacity(4);
    if let Some(idx) = stem.rfind("ie") {
        let mut s = String::with_capacity(stem.len());
        s.push_str(&stem[..idx]);
        s.push('e');
        s.push_str(&stem[idx + 2..]);
        res.push(s);
    }
    if let Some(idx) = stem.rfind("ue") {
        let mut s = String::with_capacity(stem.len());
        s.push_str(&stem[..idx]);
        s.push('o');
        s.push_str(&stem[idx + 2..]);
        res.push(s);
        let mut su = String::with_capacity(stem.len());
        su.push_str(&stem[..idx]);
        su.push('u');
        su.push_str(&stem[idx + 2..]);
        res.push(su);
    }
    // Sandal/raising `i`→`e` (`pidió`→`pedir`, `sintió`→`sentir`, `sirvo`→`servir`, `repito`→`repetir`)
    if let Some(idx) = stem.rfind('i') {
        let mut s = String::with_capacity(stem.len());
        s.push_str(&stem[..idx]);
        s.push('e');
        s.push_str(&stem[idx + 1..]);
        res.push(s);
    }
    // Sandal `u`→`o` (`durmió`→`dormir`, `murió`→`morir`)
    if let Some(idx) = stem.rfind('u') {
        let mut s = String::with_capacity(stem.len());
        s.push_str(&stem[..idx]);
        s.push('o');
        s.push_str(&stem[idx + 1..]);
        res.push(s);
    }
    res
}

/// Nouns, adjectives, plurals, gender agreement, superlatives, diminutives, and `-mente` adverbs.
fn deinflect_nouns_adjs_advs(lower: &str, out: &mut Vec<Candidate>) {
    let clen = lower.chars().count();

    // 1. `-mente` adverbs (`rápidamente`→`rápido`, `fácilmente`→`fácil`, `claramente`→`claro`)
    if clen >= 7
        && let Some(base) = lower.strip_suffix("mente")
        && base.chars().count() >= 3
    {
        out.push(Candidate::new(base.to_owned(), "adverb -mente", pos::ADJ));
        if let Some(masc) = base.strip_suffix('a') {
            out.push(Candidate::new(
                format!("{masc}o"),
                "adverb -mente",
                pos::ADJ,
            ));
        }
    }

    // 2. Superlatives (`-ísimo/-ísima/-ísimos/-ísimas`, `-érrimo/-érrima`)
    for suf in ["ísimos", "ísimas", "ísimo", "ísima"] {
        if let Some(stem) = lower.strip_suffix(suf)
            && stem.chars().count() >= 2
        {
            if let Some(s) = stem.strip_suffix("qu") {
                // `riquísimo`→`rico`, `poquísimo`→`poco`
                out.push(Candidate::new(format!("{s}co"), "superlative", pos::ADJ));
            } else if let Some(s) = stem.strip_suffix("gu") {
                // `larguísimo`→`largo`
                out.push(Candidate::new(format!("{s}go"), "superlative", pos::ADJ));
            } else if let Some(s) = stem.strip_suffix('c') {
                // `felicísimo`→`feliz`, `capacísimo`→`capaz`
                out.push(Candidate::new(format!("{s}z"), "superlative", pos::ADJ));
            }
            out.push(Candidate::new(format!("{stem}o"), "superlative", pos::ADJ));
            out.push(Candidate::new(format!("{stem}e"), "superlative", pos::ADJ));
            out.push(Candidate::new(stem.to_owned(), "superlative", pos::ADJ));
            break;
        }
    }

    // 3. Plurals (`-ces`→`-z`, `-es` with accent restoration/removal, `-s`)
    if clen >= 4
        && let Some(stem) = lower.strip_suffix("ces")
    {
        let cand = format!("{stem}z");
        out.push(Candidate::new(cand.clone(), "plural", pos::NOUN | pos::ADJ));
        let unacc = strip_spanish_accents(&cand);
        if unacc != cand {
            out.push(Candidate::new(unacc, "plural", pos::NOUN | pos::ADJ));
        }
    }

    if clen >= 4
        && let Some(stem) = lower.strip_suffix("es")
    {
        out.push(Candidate::new(
            stem.to_owned(),
            "plural",
            pos::NOUN | pos::ADJ,
        ));
        // Words ending in `-ón`/`-án`/`-ín`/`-én`/`-és` lose their accent in plural (`naciones`→`nación`, `franceses`→`francés`, `corazones`→`corazón`, `jardines`→`jardín`)
        if matches!(stem.chars().last(), Some('n' | 's'))
            && let Some(acc) = accent_last_vowel(stem)
        {
            out.push(Candidate::new(acc, "plural", pos::NOUN | pos::ADJ));
        }
        // Words gaining an accent in plural (`jóvenes`→`joven`, `imágenes`→`imagen`, `exámenes`→`examen`, `crímenes`→`crimen`, `caracteres`→`carácter`)
        let unacc = strip_spanish_accents(stem);
        if unacc != stem {
            out.push(Candidate::new(unacc, "plural", pos::NOUN | pos::ADJ));
        }
    }

    if clen >= 3
        && let Some(stem) = lower.strip_suffix('s')
    {
        out.push(Candidate::new(
            stem.to_owned(),
            "plural",
            pos::NOUN | pos::ADJ,
        ));
        // Feminine plural `-as` → masculine `-o` (`buenas`→`bueno`, `rojas`→`rojo`) and `-os` (`varias`→`varios`, `ambas`→`ambos`)
        if let Some(m) = stem.strip_suffix('a')
            && m.chars().count() >= 2
        {
            out.push(Candidate::new(
                format!("{m}o"),
                "fem. plural",
                pos::NOUN | pos::ADJ,
            ));
            out.push(Candidate::new(
                format!("{m}os"),
                "fem. plural",
                pos::DET | pos::ADJ,
            ));
        }
        emit_feminine_to_masculine(stem, "fem. plural", out);
    }

    // 4. Feminine singular → Masculine singular (`roja`→`rojo`, `trabajadora`→`trabajador`, `francesa`→`francés`)
    if clen >= 3
        && let Some(m) = lower.strip_suffix('a')
        && m.chars().count() >= 2
    {
        out.push(Candidate::new(
            format!("{m}o"),
            "feminine",
            pos::NOUN | pos::ADJ,
        ));
    }
    emit_feminine_to_masculine(lower, "feminine", out);

    // 5. Diminutives & augmentatives (`perrito`→`perro`, `casita`→`casa`, `cafecito`→`café`, `poquito`→`poco`, `amiguito`→`amigo`)
    // Emitted after regular rules so lexicalized words (`camiseta`, `ventanilla`) hit directly first.
    const DIM_AUG: &[(&str, bool)] = &[
        ("ecitos", false),
        ("ecitas", true),
        ("ecito", false),
        ("ecita", true),
        ("citos", false),
        ("citas", true),
        ("cito", false),
        ("cita", true),
        ("cillos", false),
        ("cillas", true),
        ("cillo", false),
        ("cilla", true),
        ("itos", false),
        ("itas", true),
        ("ito", false),
        ("ita", true),
        ("illos", false),
        ("illas", true),
        ("illo", false),
        ("illa", true),
        ("icos", false),
        ("icas", true),
        ("ico", false),
        ("ica", true),
        ("uelos", false),
        ("uelas", true),
        ("uelo", false),
        ("uela", true),
        ("azos", false),
        ("azas", true),
        ("azo", false),
        ("aza", true),
        ("otes", false),
        ("otas", true),
        ("ote", false),
        ("ota", true),
    ];
    if clen >= 5 {
        for &(suf, fem) in DIM_AUG {
            if let Some(stem) = lower.strip_suffix(suf)
                && stem.chars().count() >= 2
            {
                let v = if fem { 'a' } else { 'o' };
                if let Some(s) = stem.strip_suffix("qu") {
                    // `poquito`→`poco`, `chiquito`→`chico`
                    out.push(Candidate::new(
                        format!("{s}c{v}"),
                        "diminutive",
                        pos::NOUN | pos::ADJ,
                    ));
                } else if let Some(s) = stem.strip_suffix("gu") {
                    // `amiguito`→`amigo`
                    out.push(Candidate::new(
                        format!("{s}g{v}"),
                        "diminutive",
                        pos::NOUN | pos::ADJ,
                    ));
                } else if let Some(s) = stem.strip_suffix('c') {
                    // `lucecita`→`luz`
                    out.push(Candidate::new(
                        format!("{s}z"),
                        "diminutive",
                        pos::NOUN | pos::ADJ,
                    ));
                }
                out.push(Candidate::new(
                    format!("{stem}{v}"),
                    "diminutive",
                    pos::NOUN | pos::ADJ,
                ));
                out.push(Candidate::new(
                    format!("{stem}e"),
                    "diminutive",
                    pos::NOUN | pos::ADJ,
                ));
                out.push(Candidate::new(
                    stem.to_owned(),
                    "diminutive",
                    pos::NOUN | pos::ADJ,
                ));
                if let Some(acc) = accent_last_vowel(stem) {
                    // `cafecito`→`café`, `corazoncito`→`corazón`
                    out.push(Candidate::new(acc, "diminutive", pos::NOUN | pos::ADJ));
                }
            }
        }
    }
}

fn emit_feminine_to_masculine(word: &str, label: &'static str, out: &mut Vec<Candidate>) {
    if word.chars().count() < 4 {
        return;
    }
    if let Some(s) = word.strip_suffix("ora") {
        out.push(Candidate::new(
            format!("{s}or"),
            label,
            pos::NOUN | pos::ADJ,
        ));
    } else if let Some(s) = word.strip_suffix("ona") {
        out.push(Candidate::new(
            format!("{s}ón"),
            label,
            pos::NOUN | pos::ADJ,
        ));
    } else if let Some(s) = word.strip_suffix("esa") {
        out.push(Candidate::new(
            format!("{s}és"),
            label,
            pos::NOUN | pos::ADJ,
        ));
    } else if let Some(s) = word.strip_suffix("ana") {
        out.push(Candidate::new(
            format!("{s}án"),
            label,
            pos::NOUN | pos::ADJ,
        ));
    } else if let Some(s) = word.strip_suffix("ina") {
        out.push(Candidate::new(
            format!("{s}ín"),
            label,
            pos::NOUN | pos::ADJ,
        ));
    } else if let Some(s) = word.strip_suffix("triz") {
        out.push(Candidate::new(format!("{s}tor"), label, pos::NOUN));
    }
}

/// Spanish reflexive pronouns for discontinuous pronominal verb & idiom detection.
const REFLEXIVE_PRONS: &[&str] = &["me", "te", "se", "nos", "os"];

/// `haber` auxiliary forms that can intervene between a Spanish reflexive pronoun and a participle
/// (`se ha ido` → `irse`, `se había dado cuenta` → `darse cuenta`).
const HABER_AUXS: &[&str] = &[
    "he",
    "has",
    "ha",
    "hemos",
    "habéis",
    "han",
    "había",
    "habías",
    "habíamos",
    "habíais",
    "habían",
    "hube",
    "hubiste",
    "hubo",
    "hubimos",
    "hubieron",
    "haya",
    "hayas",
    "hayamos",
    "hayan",
    "hubiera",
    "hubieras",
    "hubiéramos",
    "hubieran",
    "hubiese",
    "hubiesen",
    "habré",
    "habrás",
    "habrá",
    "habremos",
    "habrán",
    "habría",
    "habrías",
    "habríamos",
    "habrían",
];

/// Find Spanish discontinuous pronominal / reflexive verbs & idioms around `hovered_span`:
/// - `se dio cuenta` → `darse cuenta`
/// - `se había dado cuenta` → `darse cuenta`
/// - `se ha ido` → `irse`
/// - `me acuerdo` → `acordarse`
/// - `se da prisa` → `darse prisa`
pub fn find_es_discontinuous(
    sentence: &str,
    hovered_span: Range<usize>,
    exists_headword: impl Fn(&str) -> bool,
) -> Option<EsDiscontinuousMatch> {
    let spans = tokenize_latin_spans(sentence);
    let idx = spans
        .iter()
        .position(|r| r.start <= hovered_span.start && hovered_span.start < r.end)?;

    let tok_raw = &sentence[spans[idx].clone()];
    let tok_norm = normalize_apostrophes(tok_raw).to_lowercase();

    // Case A: Hovering the verb (preceded within 1..=2 tokens by a reflexive pronoun, optionally across `haber`).
    let verb_cands: Vec<Candidate> = deinflect(&tok_norm)
        .into_iter()
        .filter(|c| {
            c.pos_mask & pos::VERB != 0
                && !c.fallback
                && (c.text.ends_with("ar")
                    || c.text.ends_with("er")
                    || c.text.ends_with("ir")
                    || c.text.ends_with("ír"))
        })
        .collect();

    if !verb_cands.is_empty() && idx > 0 {
        let lo = idx.saturating_sub(2);
        for ri in (lo..idx).rev() {
            let prev = normalize_apostrophes(&sentence[spans[ri].clone()]).to_lowercase();
            if !REFLEXIVE_PRONS.contains(&prev.as_str()) {
                continue;
            }
            // If 2 tokens back, the intervening token must be a `haber` auxiliary or another clitic.
            if idx - ri == 2 {
                let mid = normalize_apostrophes(&sentence[spans[ri + 1].clone()]).to_lowercase();
                if !HABER_AUXS.contains(&mid.as_str()) && !SINGLE_ENCLITICS.contains(&mid.as_str())
                {
                    continue;
                }
            }
            for vc in &verb_cands {
                let refl_inf = format!("{}se", vc.text);
                // Check 2-word / 3-word reflexive idiom first (`darse cuenta`, `darse prisa`, `ponerse de acuerdo`, `hacerse cargo`)
                if idx + 2 < spans.len() {
                    let w1 =
                        normalize_apostrophes(&sentence[spans[idx + 1].clone()]).to_lowercase();
                    let w2 =
                        normalize_apostrophes(&sentence[spans[idx + 2].clone()]).to_lowercase();
                    let mwe3 = format!("{refl_inf} {w1} {w2}");
                    if exists_headword(&mwe3) {
                        return Some(EsDiscontinuousMatch {
                            lemma: mwe3,
                            primary_span: spans[ri].start..spans[idx + 2].end,
                            secondary_span: spans[idx].clone(),
                            trace: format!(
                                "reflexive: {}",
                                &sentence[spans[ri].start..spans[idx + 2].end]
                            ),
                        });
                    }
                }
                if idx + 1 < spans.len() {
                    let w1 =
                        normalize_apostrophes(&sentence[spans[idx + 1].clone()]).to_lowercase();
                    let mwe2 = format!("{refl_inf} {w1}");
                    if exists_headword(&mwe2) {
                        return Some(EsDiscontinuousMatch {
                            lemma: mwe2,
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
                    return Some(EsDiscontinuousMatch {
                        lemma: refl_inf,
                        primary_span: spans[idx].clone(),
                        secondary_span: spans[ri].clone(),
                        trace: format!("reflexive: {} … {}", &sentence[spans[ri].clone()], tok_raw),
                    });
                }
            }
        }
    }

    // Case B: Hovering the reflexive pronoun itself (`se` in `se dio cuenta` or `se ha ido`).
    if REFLEXIVE_PRONS.contains(&tok_norm.as_str()) && idx + 1 < spans.len() {
        let mut vi = idx + 1;
        let next_w = normalize_apostrophes(&sentence[spans[vi].clone()]).to_lowercase();
        if (HABER_AUXS.contains(&next_w.as_str()) || SINGLE_ENCLITICS.contains(&next_w.as_str()))
            && vi + 1 < spans.len()
        {
            vi += 1;
        }
        let vraw = &sentence[spans[vi].clone()];
        let vnorm = normalize_apostrophes(vraw).to_lowercase();
        for vc in deinflect(&vnorm).into_iter().filter(|c| {
            c.pos_mask & pos::VERB != 0
                && !c.fallback
                && (c.text.ends_with("ar")
                    || c.text.ends_with("er")
                    || c.text.ends_with("ir")
                    || c.text.ends_with("ír"))
        }) {
            let refl_inf = format!("{}se", vc.text);
            if vi + 1 < spans.len() {
                let w1 = normalize_apostrophes(&sentence[spans[vi + 1].clone()]).to_lowercase();
                let mwe2 = format!("{refl_inf} {w1}");
                if exists_headword(&mwe2) {
                    return Some(EsDiscontinuousMatch {
                        lemma: mwe2,
                        primary_span: spans[idx].start..spans[vi + 1].end,
                        secondary_span: spans[vi].clone(),
                        trace: format!(
                            "reflexive: {}",
                            &sentence[spans[idx].start..spans[vi + 1].end]
                        ),
                    });
                }
            }
            if exists_headword(&refl_inf) {
                return Some(EsDiscontinuousMatch {
                    lemma: refl_inf,
                    primary_span: spans[idx].clone(),
                    secondary_span: spans[vi].clone(),
                    trace: format!("reflexive: {tok_raw} … {vraw}"),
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
    fn spanish_enclitics_with_accent_restoration_and_imperatives() {
        assert!(has("levantarse", "levantar"));
        assert!(has("levantarse", "levantarse"));
        assert!(has("diciéndoselo", "decir"));
        assert!(has("diciéndolo", "decir"));
        assert!(has("dímelo", "decir"));
        assert!(has("dime", "decir"));
        assert!(has("dámelo", "dar"));
        assert!(has("decírselo", "decir"));
        assert!(has("háblame", "hablar"));
        assert!(has("siéntate", "sentar"));
        assert!(has("siéntate", "sentarse"));
        assert!(has("vámonos", "ir"));
        assert!(has("vámonos", "irse"));
        assert!(has("sentaos", "sentar"));
        assert!(has("idos", "ir"));
        assert!(has("oírselo", "oír"));
        assert!(has("durmiéndose", "dormir"));
        assert!(has("leyéndola", "leer"));
    }

    #[test]
    fn spanish_irregulars_prefix_projection_orthography_and_boot_verbs() {
        // Core irregulars & literary tenses (incl. vos & future subjunctive)
        assert!(has("fuimos", "ser"));
        assert!(has("fuimos", "ir"));
        assert!(has("yendo", "ir"));
        assert!(has("sos", "ser"));
        assert!(has("hablás", "hablar"));
        assert!(has("comés", "comer"));
        assert!(has("vivís", "vivir"));
        assert!(has("hubiere", "haber"));
        assert!(has("estuviera", "estar"));
        assert!(has("dijeron", "decir"));
        assert!(has("hizo", "hacer"));
        assert!(has("quiso", "querer"));
        assert!(has("supo", "saber"));
        assert!(has("cupo", "caber"));
        assert!(has("anduvo", "andar"));
        assert!(has("oyó", "oír"));
        assert!(has("conduje", "conducir"));
        assert!(has("tradujeron", "traducir"));
        // Prefix projection
        assert!(has("detuvo", "detener"));
        assert!(has("mantuvo", "mantener"));
        assert!(has("supuso", "suponer"));
        assert!(has("propuso", "proponer"));
        assert!(has("deshizo", "deshacer"));
        assert!(has("contradijo", "contradecir"));
        assert!(has("sonrió", "sonreír"));
        assert!(has("mantén", "mantener"));
        // Orthographic & boot/sandal verbs
        assert!(has("busqué", "buscar"));
        assert!(has("llegué", "llegar"));
        assert!(has("empecé", "empezar"));
        assert!(has("comience", "comenzar"));
        assert!(has("averigüé", "averiguar"));
        assert!(has("conozco", "conocer"));
        assert!(has("cojo", "coger"));
        assert!(has("sigo", "seguir"));
        assert!(has("construyó", "construir"));
        assert!(has("leyeron", "leer"));
        assert!(has("pienso", "pensar"));
        assert!(has("vuelvo", "volver"));
        assert!(has("pidió", "pedir"));
        assert!(has("durmió", "dormir"));
        assert!(has("abiertas", "abrir"));
        assert!(has("hechas", "hacer"));
        assert!(has("escritos", "escribir"));
    }

    #[test]
    fn spanish_nouns_adjs_apocopes_superlatives_diminutives_and_reflexives() {
        assert!(has("al", "a"));
        assert!(has("del", "de"));
        assert!(has("luces", "luz"));
        assert!(has("veces", "vez"));
        assert!(has("naciones", "nación"));
        assert!(has("jóvenes", "joven"));
        assert!(has("imágenes", "imagen"));
        assert!(has("trabajadoras", "trabajador"));
        assert!(has("francesa", "francés"));
        assert!(has("buen", "bueno"));
        assert!(has("gran", "grande"));
        assert!(has("felicísimo", "feliz"));
        assert!(has("riquísima", "rico"));
        assert!(has("paupérrimo", "pobre"));
        assert!(has("rápidamente", "rápido"));
        assert!(has("fácilmente", "fácil"));
        assert!(has("casita", "casa"));
        assert!(has("poquito", "poco"));
        assert!(has("cafecito", "café"));

        let s1 = "Ella se dio cuenta del error.";
        let dio = s1.find("dio").unwrap()..s1.find("dio").unwrap() + 3;
        let m1 = find_es_discontinuous(s1, dio, |w| w == "darse cuenta").expect("darse cuenta");
        assert_eq!(m1.lemma, "darse cuenta");

        let s2 = "Juan se ha ido temprano.";
        let ido = s2.find("ido").unwrap()..s2.find("ido").unwrap() + 3;
        let m2 = find_es_discontinuous(s2, ido, |w| w == "irse").expect("irse");
        assert_eq!(m2.lemma, "irse");
    }

    #[test]
    #[ignore = "evaluates clean-room Spanish deinflector against 20k Wiktionary oracle in HANSTAT_ES_ORACLE"]
    fn evaluate_spanish_wiktionary_oracle() {
        let path = std::env::var("HANSTAT_ES_ORACLE").expect("set HANSTAT_ES_ORACLE");
        let txt = std::fs::read_to_string(&path).expect("read oracle");
        let mut total = 0usize;
        let mut hit = 0usize;
        let mut misses: Vec<(String, String)> = Vec::new();
        for line in txt.lines() {
            let Some((form, lemma)) = line.split_once('\t') else {
                continue;
            };
            total += 1;
            let cands = deinflect(form);
            if cands.iter().any(|c| c.text == lemma) {
                hit += 1;
            } else if misses.len() < 40 && form.chars().count() >= 5 {
                misses.push((form.to_owned(), lemma.to_owned()));
            }
        }
        let pct = 100.0 * hit as f64 / total.max(1) as f64;
        println!("ORACLE es: {hit}/{total} ({pct:.2}% recall); sample len>=5 misses: {misses:?}");
        assert!(
            pct >= 95.0,
            "Spanish oracle recall {pct:.2}% below 95% target"
        );
    }
}
