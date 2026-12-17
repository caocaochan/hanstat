//! Clean-room English morphological deinflector, US↔UK spelling normalizer,
//! and separable phrasal-verb matcher.
//!
//! Written from public reference grammars (`docs/european-deinflection-spec.md`).

use crate::eu_morph::{
    Candidate, dedup_candidates, normalize_apostrophes, pos, tokenize_latin_spans,
};
use std::collections::HashMap;
use std::ops::Range;
use std::sync::OnceLock;

/// Result of a separable English phrasal verb match (e.g. `picked … up` → `pick up`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PhrasalMatch {
    /// Combined dictionary headword, e.g. `"pick up"`.
    pub lemma: String,
    /// Span of the verb token in the source text.
    pub verb_span: Range<usize>,
    /// Span of the particle token in the source text.
    pub particle_span: Range<usize>,
    /// Display trace string, e.g. `"phrasal verb: picked … up"`.
    pub trace: String,
}

/// Productive English verb prefixes that project irregular verb paradigms
/// (`understood` → `understand`, `overcame` → `overcome`, `withdrew` → `withdraw`).
const VERB_PREFIXES: &[&str] = &[
    "counter", "under", "inter", "super", "trans", "over", "fore", "with", "back", "down", "out",
    "mis", "pre", "sub", "dis", "for", "be", "un", "re", "up", "in", "en",
];

/// Contractions → `(expanded lemma, trace, pos_mask)`.
const CONTRACTIONS: &[(&str, &str, &str, u16)] = &[
    ("don't", "do", "contraction", pos::VERB),
    ("doesn't", "do", "contraction", pos::VERB),
    ("didn't", "do", "contraction", pos::VERB),
    ("won't", "will", "contraction", pos::VERB),
    ("can't", "can", "contraction", pos::VERB),
    ("cannot", "can", "negative", pos::VERB),
    ("shan't", "shall", "contraction", pos::VERB),
    ("isn't", "be", "contraction", pos::VERB),
    ("aren't", "be", "contraction", pos::VERB),
    ("wasn't", "be", "contraction", pos::VERB),
    ("weren't", "be", "contraction", pos::VERB),
    ("ain't", "be", "contraction", pos::VERB),
    ("haven't", "have", "contraction", pos::VERB),
    ("hasn't", "have", "contraction", pos::VERB),
    ("hadn't", "have", "contraction", pos::VERB),
    ("wouldn't", "would", "contraction", pos::VERB),
    ("couldn't", "could", "contraction", pos::VERB),
    ("shouldn't", "should", "contraction", pos::VERB),
    ("mustn't", "must", "contraction", pos::VERB),
    ("mightn't", "might", "contraction", pos::VERB),
    ("needn't", "need", "contraction", pos::VERB),
    ("daren't", "dare", "contraction", pos::VERB),
    ("oughtn't", "ought", "contraction", pos::VERB),
    ("let's", "let", "contraction", pos::VERB),
    ("i'm", "be", "contraction", pos::VERB),
    ("i've", "have", "contraction", pos::VERB),
    ("i'll", "will", "contraction", pos::VERB),
    ("i'd", "would", "contraction", pos::VERB),
    ("you're", "be", "contraction", pos::VERB),
    ("you've", "have", "contraction", pos::VERB),
    ("you'll", "will", "contraction", pos::VERB),
    ("you'd", "would", "contraction", pos::VERB),
    ("we're", "be", "contraction", pos::VERB),
    ("we've", "have", "contraction", pos::VERB),
    ("we'll", "will", "contraction", pos::VERB),
    ("we'd", "would", "contraction", pos::VERB),
    ("they're", "be", "contraction", pos::VERB),
    ("they've", "have", "contraction", pos::VERB),
    ("they'll", "will", "contraction", pos::VERB),
    ("they'd", "would", "contraction", pos::VERB),
    ("he's", "be", "contraction", pos::VERB),
    ("she's", "be", "contraction", pos::VERB),
    ("it's", "be", "contraction", pos::VERB),
    ("that's", "that", "contraction", pos::PRON),
    ("there's", "there", "contraction", pos::ADV),
    ("here's", "here", "contraction", pos::ADV),
    ("what's", "what", "contraction", pos::PRON),
    ("who's", "who", "contraction", pos::PRON),
    ("where's", "where", "contraction", pos::ADV),
    ("when's", "when", "contraction", pos::ADV),
    ("how's", "how", "contraction", pos::ADV),
    ("'tis", "be", "archaic contraction", pos::VERB),
    ("'twas", "be", "archaic contraction", pos::VERB),
];

/// Irregular verb paradigms: `(base_infinitive, &[inflected forms])`.
const IRREGULAR_VERBS: &[(&str, &[&str])] = &[
    ("abide", &["abode", "abidden"]),
    ("arise", &["arose", "arisen"]),
    ("awake", &["awoke", "awoken"]),
    (
        "be",
        &[
            "am", "is", "are", "was", "were", "been", "being", "art", "wast", "wert",
        ],
    ),
    ("bear", &["bore", "borne", "born", "bare"]),
    ("beat", &["beaten"]),
    ("become", &["became"]),
    ("befall", &["befell", "befallen"]),
    ("beget", &["begot", "begat", "begotten"]),
    ("begin", &["began", "begun"]),
    ("behold", &["beheld"]),
    ("bend", &["bent"]),
    ("bereave", &["bereft"]),
    ("beseech", &["besought"]),
    ("beset", &["beset"]),
    ("bet", &["betted"]),
    ("bid", &["bade", "bidden"]),
    ("bind", &["bound"]),
    ("bite", &["bit", "bitten"]),
    ("bleed", &["bled"]),
    ("blow", &["blew", "blown"]),
    ("break", &["broke", "broken"]),
    ("breed", &["bred"]),
    ("bring", &["brought"]),
    ("build", &["built"]),
    ("burn", &["burnt"]),
    ("buy", &["bought"]),
    ("can", &["could"]),
    ("catch", &["caught"]),
    ("chide", &["chid", "chidden"]),
    ("choose", &["chose", "chosen"]),
    ("cleave", &["cleft", "clove", "cloven"]),
    ("cling", &["clung"]),
    ("clothe", &["clad"]),
    ("come", &["came"]),
    ("creep", &["crept"]),
    ("crow", &["crew"]),
    ("dare", &["durst"]),
    ("deal", &["dealt"]),
    ("dig", &["dug"]),
    ("dive", &["dove"]),
    ("do", &["does", "did", "done", "dost", "doth"]),
    ("draw", &["drew", "drawn"]),
    ("dream", &["dreamt"]),
    ("drink", &["drank", "drunk", "drunken"]),
    ("drive", &["drove", "driven"]),
    ("dwell", &["dwelt"]),
    ("eat", &["ate", "eaten"]),
    ("fall", &["fell", "fallen"]),
    ("feed", &["fed"]),
    ("feel", &["felt"]),
    ("fight", &["fought"]),
    ("find", &["found"]),
    ("flee", &["fled"]),
    ("fling", &["flung"]),
    ("fly", &["flew", "flown"]),
    ("forbear", &["forbore", "forborne"]),
    ("forbid", &["forbade", "forbad", "forbidden"]),
    ("forget", &["forgot", "forgotten"]),
    ("forgive", &["forgave", "forgiven"]),
    ("forsake", &["forsook", "forsaken"]),
    ("freeze", &["froze", "frozen"]),
    ("get", &["got", "gotten"]),
    ("gild", &["gilt"]),
    ("gird", &["girt"]),
    ("give", &["gave", "given"]),
    ("go", &["goes", "went", "gone"]),
    ("grind", &["ground"]),
    ("grow", &["grew", "grown"]),
    ("hang", &["hung"]),
    ("have", &["has", "had", "hast", "hath"]),
    ("hear", &["heard"]),
    ("heave", &["hove"]),
    ("hew", &["hewn"]),
    ("hide", &["hid", "hidden"]),
    ("hold", &["held"]),
    ("keep", &["kept"]),
    ("kneel", &["knelt"]),
    ("know", &["knew", "known"]),
    ("lade", &["laden"]),
    ("lay", &["laid"]),
    ("lead", &["led"]),
    ("lean", &["leant"]),
    ("leap", &["leapt"]),
    ("learn", &["learnt"]),
    ("leave", &["left"]),
    ("lend", &["lent"]),
    ("lie", &["lay", "lain"]),
    ("light", &["lit"]),
    ("lose", &["lost"]),
    ("make", &["made"]),
    ("may", &["might"]),
    ("mean", &["meant"]),
    ("meet", &["met"]),
    ("melt", &["molten"]),
    ("mow", &["mown"]),
    ("pay", &["paid"]),
    ("plead", &["pled"]),
    ("prove", &["proven"]),
    ("read", &["read"]),
    ("rend", &["rent"]),
    ("ride", &["rode", "ridden"]),
    ("ring", &["rang", "rung"]),
    ("rise", &["rose", "risen"]),
    ("rive", &["riven"]),
    ("run", &["ran"]),
    ("saw", &["sawn"]),
    ("say", &["said", "says"]),
    ("see", &["saw", "seen"]),
    ("seek", &["sought"]),
    ("sell", &["sold"]),
    ("send", &["sent"]),
    ("sew", &["sewn"]),
    ("shake", &["shook", "shaken"]),
    ("shall", &["should", "shalt"]),
    ("shave", &["shaven"]),
    ("shear", &["shore", "shorn"]),
    ("shine", &["shone"]),
    ("shoe", &["shod"]),
    ("shoot", &["shot"]),
    ("show", &["shown"]),
    ("shrink", &["shrank", "shrunk", "shrunken"]),
    ("sing", &["sang", "sung"]),
    ("sink", &["sank", "sunk", "sunken"]),
    ("sit", &["sat"]),
    ("slay", &["slew", "slain"]),
    ("sleep", &["slept"]),
    ("slide", &["slid"]),
    ("sling", &["slung"]),
    ("slink", &["slunk"]),
    ("smell", &["smelt"]),
    ("smite", &["smote", "smitten"]),
    ("sow", &["sown"]),
    ("speak", &["spoke", "spoken"]),
    ("speed", &["sped"]),
    ("spell", &["spelt"]),
    ("spend", &["spent"]),
    ("spill", &["spilt"]),
    ("spin", &["spun", "span"]),
    ("spit", &["spat"]),
    ("spoil", &["spoilt"]),
    ("spring", &["sprang", "sprung"]),
    ("stand", &["stood"]),
    ("stave", &["stove"]),
    ("steal", &["stole", "stolen"]),
    ("stick", &["stuck"]),
    ("sting", &["stung"]),
    ("stink", &["stank", "stunk"]),
    ("strew", &["strewn"]),
    ("stride", &["strode", "stridden"]),
    ("strike", &["struck", "stricken"]),
    ("string", &["strung"]),
    ("strive", &["strove", "striven"]),
    ("swear", &["swore", "sworn"]),
    ("sweep", &["swept"]),
    ("swell", &["swollen"]),
    ("swim", &["swam", "swum"]),
    ("swing", &["swung"]),
    ("take", &["took", "taken"]),
    ("teach", &["taught"]),
    ("tear", &["tore", "torn"]),
    ("tell", &["told"]),
    ("think", &["thought"]),
    ("thrive", &["throve", "thriven"]),
    ("throw", &["threw", "thrown"]),
    ("tread", &["trod", "trodden"]),
    ("wake", &["woke", "woken"]),
    ("wear", &["wore", "worn"]),
    ("weave", &["wove", "woven"]),
    ("wed", &["wedded"]),
    ("weep", &["wept"]),
    ("will", &["would", "wilt"]),
    ("win", &["won"]),
    ("wind", &["wound"]),
    ("wring", &["wrung"]),
    ("write", &["wrote", "written"]),
];

/// Irregular noun plurals: `(plural, singular)`.
const IRREGULAR_NOUNS: &[(&str, &str)] = &[
    ("children", "child"),
    ("men", "man"),
    ("women", "woman"),
    ("gentlemen", "gentleman"),
    ("policemen", "policeman"),
    ("firemen", "fireman"),
    ("fishermen", "fisherman"),
    ("chairmen", "chairman"),
    ("spokesmen", "spokesman"),
    ("workmen", "workman"),
    ("businessmen", "businessman"),
    ("mice", "mouse"),
    ("lice", "louse"),
    ("geese", "goose"),
    ("teeth", "tooth"),
    ("feet", "foot"),
    ("oxen", "ox"),
    ("brethren", "brother"),
    ("people", "person"),
    ("dice", "die"),
    ("pence", "penny"),
    ("calves", "calf"),
    ("elves", "elf"),
    ("halves", "half"),
    ("knives", "knife"),
    ("leaves", "leaf"),
    ("lives", "life"),
    ("loaves", "loaf"),
    ("scarves", "scarf"),
    ("selves", "self"),
    ("sheaves", "sheaf"),
    ("shelves", "shelf"),
    ("thieves", "thief"),
    ("wives", "wife"),
    ("wolves", "wolf"),
    ("hooves", "hoof"),
    ("dwarves", "dwarf"),
    ("wharves", "wharf"),
    ("criteria", "criterion"),
    ("phenomena", "phenomenon"),
    ("automata", "automaton"),
    ("analyses", "analysis"),
    ("axes", "axis"),
    ("bases", "basis"),
    ("crises", "crisis"),
    ("diagnoses", "diagnosis"),
    ("ellipses", "ellipsis"),
    ("hypotheses", "hypothesis"),
    ("metamorphoses", "metamorphosis"),
    ("oases", "oasis"),
    ("parentheses", "parenthesis"),
    ("paralyses", "paralysis"),
    ("syntheses", "synthesis"),
    ("theses", "thesis"),
    ("indices", "index"),
    ("appendices", "appendix"),
    ("matrices", "matrix"),
    ("vertices", "vertex"),
    ("vortices", "vortex"),
    ("apices", "apex"),
    ("codices", "codex"),
    ("alumnae", "alumna"),
    ("alumni", "alumnus"),
    ("antennae", "antenna"),
    ("bacilli", "bacillus"),
    ("cacti", "cactus"),
    ("foci", "focus"),
    ("formulae", "formula"),
    ("fungi", "fungus"),
    ("genera", "genus"),
    ("larvae", "larva"),
    ("loci", "locus"),
    ("nebulae", "nebula"),
    ("nuclei", "nucleus"),
    ("ova", "ovum"),
    ("radii", "radius"),
    ("stimuli", "stimulus"),
    ("strata", "stratum"),
    ("syllabi", "syllabus"),
    ("vertebrae", "vertebra"),
    ("addenda", "addendum"),
    ("bacteria", "bacterium"),
    ("curricula", "curriculum"),
    ("data", "datum"),
    ("errata", "erratum"),
    ("media", "medium"),
    ("memoranda", "memorandum"),
    ("millennia", "millennium"),
    ("spectra", "spectrum"),
    ("symposia", "symposium"),
    ("bureaux", "bureau"),
    ("chateaux", "chateau"),
    ("plateaux", "plateau"),
    ("tableaux", "tableau"),
    ("seraphim", "seraph"),
    ("cherubim", "cherub"),
];

/// Irregular adjective & adverb comparisons: `(form, lemma, trace, pos_mask)`.
const IRREGULAR_ADJ_ADV: &[(&str, &str, &str, u16)] = &[
    ("better", "good", "comparative", pos::ADJ),
    ("better", "well", "comparative", pos::ADV),
    ("best", "good", "superlative", pos::ADJ),
    ("best", "well", "superlative", pos::ADV),
    ("worse", "bad", "comparative", pos::ADJ | pos::ADV),
    ("worst", "bad", "superlative", pos::ADJ | pos::ADV),
    ("farther", "far", "comparative", pos::ADJ | pos::ADV),
    ("farthest", "far", "superlative", pos::ADJ | pos::ADV),
    ("further", "far", "comparative", pos::ADJ | pos::ADV),
    ("furthest", "far", "superlative", pos::ADJ | pos::ADV),
    ("elder", "old", "comparative", pos::ADJ),
    ("eldest", "old", "superlative", pos::ADJ),
    ("less", "little", "comparative", pos::ADJ | pos::ADV),
    ("lesser", "little", "comparative", pos::ADJ),
    ("least", "little", "superlative", pos::ADJ | pos::ADV),
    ("more", "much", "comparative", pos::ADJ | pos::ADV),
    ("more", "many", "comparative", pos::ADJ),
    ("most", "much", "superlative", pos::ADJ | pos::ADV),
    ("most", "many", "superlative", pos::ADJ),
    ("inner", "in", "comparative", pos::ADJ),
    ("outer", "out", "comparative", pos::ADJ),
    ("upper", "up", "comparative", pos::ADJ),
];

/// Lexical US ↔ UK pairs not covered by productive suffix rules.
const US_UK_PAIRS: &[(&str, &str)] = &[
    ("gray", "grey"),
    ("tire", "tyre"),
    ("jail", "gaol"),
    ("plow", "plough"),
    ("check", "cheque"),
    ("draft", "draught"),
    ("program", "programme"),
    ("jewelry", "jewellery"),
    ("aluminum", "aluminium"),
    ("maneuver", "manoeuvre"),
    ("airplane", "aeroplane"),
    ("pajamas", "pyjamas"),
    ("skeptic", "sceptic"),
    ("skeptical", "sceptical"),
    ("mustache", "moustache"),
    ("artifact", "artefact"),
    ("aging", "ageing"),
    ("judgment", "judgement"),
    ("acknowledgment", "acknowledgement"),
    ("fulfill", "fulfil"),
    ("skillful", "skilful"),
    ("enroll", "enrol"),
    ("installment", "instalment"),
    ("marvelous", "marvellous"),
    ("woolen", "woollen"),
    ("counselor", "counsellor"),
    ("mold", "mould"),
    ("smolder", "smoulder"),
    ("cozy", "cosy"),
    ("curb", "kerb"),
    ("donut", "doughnut"),
    ("sulfate", "sulphate"),
    ("sulfur", "sulphur"),
    ("mom", "mum"),
    ("story", "storey"),
    ("wagon", "waggon"),
    ("ax", "axe"),
    ("vise", "vice"),
    ("licorice", "liquorice"),
    ("specialty", "speciality"),
    ("pajama", "pyjama"),
    ("pediatric", "paediatric"),
    ("anemia", "anaemia"),
    ("anesthesia", "anaesthesia"),
    ("encyclopedia", "encyclopaedia"),
    ("esthetic", "aesthetic"),
    ("fetus", "foetus"),
    ("medieval", "mediaeval"),
    ("diarrhea", "diarrhoea"),
    ("maneuvered", "manoeuvred"),
];

fn irregular_verb_map() -> &'static HashMap<&'static str, Vec<&'static str>> {
    static MAP: OnceLock<HashMap<&'static str, Vec<&'static str>>> = OnceLock::new();
    MAP.get_or_init(|| {
        let mut m: HashMap<&'static str, Vec<&'static str>> = HashMap::new();
        for &(base, forms) in IRREGULAR_VERBS {
            for &form in forms {
                let entry = m.entry(form).or_default();
                if !entry.contains(&base) {
                    entry.push(base);
                }
            }
        }
        m
    })
}

fn irregular_noun_map() -> &'static HashMap<&'static str, &'static str> {
    static MAP: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    MAP.get_or_init(|| IRREGULAR_NOUNS.iter().copied().collect())
}

/// Produce US ↔ UK orthographic equivalents for `word` (excluding `word` itself).
pub fn us_uk_variants(word: &str) -> Vec<String> {
    let lower = word.to_lowercase();
    let mut out = Vec::new();
    let mut push = |v: String| {
        if !v.is_empty() && v != lower && !out.contains(&v) {
            out.push(v);
        }
    };

    for &(us, uk) in US_UK_PAIRS {
        if lower == us {
            push(uk.to_owned());
        } else if lower == uk {
            push(us.to_owned());
        }
    }

    // Productive suffix rules (min length guards avoid mangling short words like "for", "more").
    if lower.len() >= 5 {
        if let Some(stem) = lower.strip_suffix("our") {
            push(format!("{stem}or"));
        } else if let Some(stem) = lower.strip_suffix("or")
            && !stem.ends_with(['o', 'e', 'i', 'u'])
        {
            push(format!("{stem}our"));
        }
        if let Some(stem) = lower.strip_suffix("ise") {
            push(format!("{stem}ize"));
        } else if let Some(stem) = lower.strip_suffix("ize") {
            push(format!("{stem}ise"));
        }
        if let Some(stem) = lower.strip_suffix("yse") {
            push(format!("{stem}yze"));
        } else if let Some(stem) = lower.strip_suffix("yze") {
            push(format!("{stem}yse"));
        }
        if let Some(stem) = lower.strip_suffix("isation") {
            push(format!("{stem}ization"));
        } else if let Some(stem) = lower.strip_suffix("ization") {
            push(format!("{stem}isation"));
        }
        if let Some(stem) = lower.strip_suffix("tre") {
            push(format!("{stem}ter"));
        } else if let Some(stem) = lower.strip_suffix("ter") {
            push(format!("{stem}tre"));
        }
        if let Some(stem) = lower.strip_suffix("bre") {
            push(format!("{stem}ber"));
        } else if let Some(stem) = lower.strip_suffix("ber") {
            push(format!("{stem}bre"));
        }
        if let Some(stem) = lower.strip_suffix("ence") {
            push(format!("{stem}ense"));
        } else if let Some(stem) = lower.strip_suffix("ense") {
            push(format!("{stem}ence"));
        }
        if let Some(stem) = lower.strip_suffix("ogue") {
            push(format!("{stem}og"));
        } else if let Some(stem) = lower.strip_suffix("og")
            && lower.len() >= 6
        {
            push(format!("{stem}ogue"));
        }
        if let Some(stem) = lower.strip_suffix("lled") {
            push(format!("{stem}led"));
        } else if let Some(stem) = lower.strip_suffix("led") {
            push(format!("{stem}lled"));
        }
        if let Some(stem) = lower.strip_suffix("lling") {
            push(format!("{stem}ling"));
        } else if let Some(stem) = lower.strip_suffix("ling") {
            push(format!("{stem}lling"));
        }
        if let Some(stem) = lower.strip_suffix("ller") {
            push(format!("{stem}ler"));
        }
    }
    out
}

/// Canonical US-folded key for English known-word matching so knowing `"color"`
/// also credits `"colour"` in a British novel.
pub fn canonical_spelling_key(lemma: &str) -> String {
    let lower = lemma.to_lowercase();
    for &(us, uk) in US_UK_PAIRS {
        if lower == uk {
            return us.to_owned();
        }
    }
    if lower.len() >= 5 {
        if let Some(stem) = lower.strip_suffix("our") {
            return format!("{stem}or");
        }
        if let Some(stem) = lower.strip_suffix("isation") {
            return format!("{stem}ization");
        }
        if let Some(stem) = lower.strip_suffix("yse") {
            return format!("{stem}yze");
        }
        if let Some(stem) = lower.strip_suffix("ogue") {
            return format!("{stem}og");
        }
    }
    lower
}

fn is_doubled_consonant(b: u8) -> bool {
    matches!(
        b,
        b'b' | b'd' | b'g' | b'l' | b'm' | b'n' | b'p' | b'r' | b't' | b'z'
    )
}

fn lookup_irregular_verb(word: &str, out: &mut Vec<Candidate>) {
    let vmap = irregular_verb_map();
    if let Some(bases) = vmap.get(word) {
        for &base in bases {
            if base != word {
                out.push(Candidate::new(base, "irregular verb", pos::VERB));
            }
        }
    }
    // Productive prefix projection: `understood` → `under` + `stood` → `understand`.
    for &pref in VERB_PREFIXES {
        if let Some(rest) = word.strip_prefix(pref)
            && rest.len() >= 2
            && let Some(bases) = vmap.get(rest)
        {
            for &base in bases {
                if base != rest {
                    out.push(Candidate::new(
                        format!("{pref}{base}"),
                        "irregular verb",
                        pos::VERB,
                    ));
                }
            }
        }
    }
}

fn deinflect_core(word: &str, out: &mut Vec<Candidate>) {
    if word.len() < 2 {
        return;
    }

    // 1. Irregular tables
    lookup_irregular_verb(word, out);
    if let Some(&sing) = irregular_noun_map().get(word) {
        out.push(Candidate::new(sing, "irregular plural", pos::NOUN));
    }
    for &(form, lemma, trace, mask) in IRREGULAR_ADJ_ADV {
        if form == word {
            out.push(Candidate::new(lemma, trace, mask));
        }
    }

    // 2. -s / -es / -ies / -ves (3sg verb or plural noun)
    if let Some(stem) = word.strip_suffix("ies")
        && stem.len() >= 2
    {
        out.push(Candidate::new(
            format!("{stem}y"),
            "plural / 3rd sg",
            pos::VERB | pos::NOUN,
        ));
    }
    if let Some(stem) = word.strip_suffix("ves")
        && stem.len() >= 2
    {
        out.push(Candidate::new(format!("{stem}f"), "plural", pos::NOUN));
        out.push(Candidate::new(format!("{stem}fe"), "plural", pos::NOUN));
    }
    if let Some(stem) = word.strip_suffix("es")
        && stem.len() >= 2
        && (stem.ends_with(['s', 'x', 'z', 'o']) || stem.ends_with("ch") || stem.ends_with("sh"))
    {
        out.push(Candidate::new(
            stem,
            "plural / 3rd sg",
            pos::VERB | pos::NOUN,
        ));
    }
    if let Some(stem) = word.strip_suffix('s')
        && stem.len() >= 2
        && !stem.ends_with('s')
    {
        out.push(Candidate::new(
            stem,
            "plural / 3rd sg",
            pos::VERB | pos::NOUN,
        ));
    }

    // 3. Past / past participle (-ed, -d, -ied, -cked, doubled consonant)
    if let Some(stem) = word.strip_suffix("ied")
        && stem.len() >= 2
    {
        out.push(Candidate::new(
            format!("{stem}y"),
            "past",
            pos::VERB | pos::ADJ,
        ));
    }
    if let Some(stem) = word.strip_suffix("cked")
        && stem.len() >= 2
    {
        out.push(Candidate::new(
            format!("{stem}c"),
            "past",
            pos::VERB | pos::ADJ,
        ));
    }
    if let Some(stem) = word.strip_suffix("ed")
        && stem.len() >= 2
    {
        let b = stem.as_bytes();
        if b.len() >= 3 && b[b.len() - 1] == b[b.len() - 2] && is_doubled_consonant(b[b.len() - 1])
        {
            out.push(Candidate::new(
                &stem[..stem.len() - 1],
                "past",
                pos::VERB | pos::ADJ,
            ));
        }
        out.push(Candidate::new(stem, "past", pos::VERB | pos::ADJ));
        out.push(Candidate::new(
            format!("{stem}e"),
            "past",
            pos::VERB | pos::ADJ,
        ));
    }

    // 3b. Archaic Early Modern English verb forms (-eth, -est, -edst, -st)
    for &(suf, trace) in &[
        ("ieth", "archaic 3sg"),
        ("eth", "archaic 3sg"),
        ("edst", "archaic 2sg past"),
        ("iest", "archaic 2sg"),
        ("est", "archaic 2sg"),
        ("dst", "archaic 2sg past"),
    ] {
        if let Some(stem) = word.strip_suffix(suf)
            && stem.len() >= 2
        {
            if suf.starts_with('i') {
                out.push(Candidate::new(format!("{stem}y"), trace, pos::VERB));
            } else {
                out.push(Candidate::new(stem, trace, pos::VERB));
                out.push(Candidate::new(format!("{stem}e"), trace, pos::VERB));
            }
        }
    }

    // 4. Present participle / gerund (-ing, -ying, -cking, doubled consonant, silent-e)
    if let Some(stem) = word.strip_suffix("ying")
        && !stem.is_empty()
    {
        out.push(Candidate::new(
            format!("{stem}ie"),
            "-ing",
            pos::VERB | pos::ADJ | pos::NOUN,
        ));
    }
    if let Some(stem) = word.strip_suffix("cking")
        && stem.len() >= 2
    {
        out.push(Candidate::new(
            format!("{stem}c"),
            "-ing",
            pos::VERB | pos::ADJ | pos::NOUN,
        ));
    }
    if let Some(stem) = word.strip_suffix("ing")
        && stem.len() >= 2
    {
        let b = stem.as_bytes();
        if b.len() >= 3 && b[b.len() - 1] == b[b.len() - 2] && is_doubled_consonant(b[b.len() - 1])
        {
            out.push(Candidate::new(
                &stem[..stem.len() - 1],
                "-ing",
                pos::VERB | pos::ADJ | pos::NOUN,
            ));
        }
        out.push(Candidate::new(
            stem,
            "-ing",
            pos::VERB | pos::ADJ | pos::NOUN,
        ));
        out.push(Candidate::new(
            format!("{stem}e"),
            "-ing",
            pos::VERB | pos::ADJ | pos::NOUN,
        ));
    }

    // 5. Comparatives & superlatives (-er, -est, -ier, -iest)
    if let Some(stem) = word.strip_suffix("ier")
        && stem.len() >= 2
    {
        out.push(Candidate::new(
            format!("{stem}y"),
            "comparative",
            pos::ADJ | pos::ADV,
        ));
    }
    if let Some(stem) = word.strip_suffix("iest")
        && stem.len() >= 2
    {
        out.push(Candidate::new(
            format!("{stem}y"),
            "superlative",
            pos::ADJ | pos::ADV,
        ));
    }
    if let Some(stem) = word.strip_suffix("er")
        && stem.len() >= 2
    {
        let b = stem.as_bytes();
        if b.len() >= 3 && b[b.len() - 1] == b[b.len() - 2] && is_doubled_consonant(b[b.len() - 1])
        {
            out.push(Candidate::new(
                &stem[..stem.len() - 1],
                "comparative",
                pos::ADJ | pos::ADV,
            ));
        }
        out.push(Candidate::new(stem, "comparative", pos::ADJ | pos::ADV));
        out.push(Candidate::new(
            format!("{stem}e"),
            "comparative",
            pos::ADJ | pos::ADV,
        ));
    }
    if let Some(stem) = word.strip_suffix("est")
        && stem.len() >= 2
    {
        let b = stem.as_bytes();
        if b.len() >= 3 && b[b.len() - 1] == b[b.len() - 2] && is_doubled_consonant(b[b.len() - 1])
        {
            out.push(Candidate::new(
                &stem[..stem.len() - 1],
                "superlative",
                pos::ADJ | pos::ADV,
            ));
        }
        out.push(Candidate::new(stem, "superlative", pos::ADJ | pos::ADV));
        out.push(Candidate::new(
            format!("{stem}e"),
            "superlative",
            pos::ADJ | pos::ADV,
        ));
    }

    // 6. Adverbs (-ly)
    if let Some(stem) = word.strip_suffix("ily")
        && stem.len() >= 2
    {
        out.push(Candidate::new(format!("{stem}y"), "adverb", pos::ADJ));
    }
    if let Some(stem) = word.strip_suffix("ally")
        && stem.len() >= 3
    {
        if stem.ends_with("ic") {
            out.push(Candidate::new(stem, "adverb", pos::ADJ));
        }
        out.push(Candidate::new(format!("{stem}al"), "adverb", pos::ADJ));
    }
    if let Some(stem) = word.strip_suffix("ly")
        && stem.len() >= 3
    {
        if stem.ends_with(['b', 'p', 't', 'g', 'k', 'c']) {
            out.push(Candidate::new(format!("{stem}le"), "adverb", pos::ADJ));
        }
        out.push(Candidate::new(stem, "adverb", pos::ADJ));
    }
}

/// Produce all candidate English dictionary lemmas for `surface`, ordered best-first.
pub fn deinflect(surface: &str) -> Vec<Candidate> {
    let norm = normalize_apostrophes(surface.trim());
    let lower = norm.to_lowercase();
    let mut out = Vec::with_capacity(24);
    if lower.is_empty() {
        return out;
    }

    // 0. Exact surface / lowercase
    out.push(Candidate::exact(lower.clone()));

    // 1. Contractions
    for &(form, lemma, trace, mask) in CONTRACTIONS {
        if form == lower {
            out.push(Candidate::new(lemma, trace, mask));
        }
    }

    // 2. Possessives (`John's`, `children's`, `dogs'`)
    if let Some(stem) = lower.strip_suffix("'s") {
        if !stem.is_empty() {
            out.push(Candidate::new(stem, "possessive", pos::NOUN | pos::PRON));
            deinflect_core(stem, &mut out);
        }
    } else if let Some(stem) = lower.strip_suffix('\'') {
        if !stem.is_empty() {
            out.push(Candidate::new(stem, "possessive", pos::NOUN));
            deinflect_core(stem, &mut out);
        }
    } else if let Some((left, right)) = lower.split_once('\'') {
        // Generic `word've`, `word'll`, `word're`, `word'd` contractions
        if matches!(right, "ve" | "ll" | "re" | "d" | "m") && !left.is_empty() {
            out.push(Candidate::new(left, "contraction", pos::ANY));
        }
    }

    // 3. Core morphological deinflection
    deinflect_core(&lower, &mut out);

    // 4. US ↔ UK fallback variants (both of the surface and of top deinflected stems)
    let snapshot: Vec<(String, u16)> = out
        .iter()
        .take(8)
        .map(|c| (c.text.clone(), c.pos_mask))
        .collect();
    for (cand_text, mask) in snapshot {
        for var in us_uk_variants(&cand_text) {
            out.push(Candidate::fallback(var, "US/UK spelling", mask));
        }
    }

    dedup_candidates(out, false)
}

/// English phrasal verb particles that commonly separate across an object NP.
const PHRASAL_PARTICLES: &[&str] = &[
    "up", "down", "out", "in", "off", "on", "away", "back", "over", "through", "around", "along",
    "apart", "by", "forth", "together", "about", "across", "after", "against", "into", "onto",
    "aside", "ahead",
];

fn is_clause_boundary(between: &str) -> bool {
    between.chars().any(|c| {
        matches!(
            c,
            '.' | '!' | '?' | ';' | ':' | ',' | '\n' | '—' | '–' | '(' | ')'
        )
    })
}

/// Detect a separable English phrasal verb involving `hovered_span` in `sentence`
/// (e.g. *"She **picked** the heavy box **up**"* → `pick up`).
///
/// `exists_headword` checks whether `"{verb_lemma} {particle}"` exists in the
/// user's English dictionary (or known lexicon).
pub fn find_phrasal_verb(
    sentence: &str,
    hovered_span: Range<usize>,
    exists_headword: impl Fn(&str) -> bool,
) -> Option<PhrasalMatch> {
    let spans = tokenize_latin_spans(sentence);
    let idx = spans
        .iter()
        .position(|r| r.start == hovered_span.start && r.end == hovered_span.end)
        .or_else(|| {
            spans
                .iter()
                .position(|r| r.start <= hovered_span.start && hovered_span.start < r.end)
        })?;

    let hovered_lower = normalize_apostrophes(&sentence[spans[idx].clone()]).to_lowercase();

    // Case A: hovering the particle — look 1..=5 tokens back for a verb.
    if PHRASAL_PARTICLES.contains(&hovered_lower.as_str()) {
        let lo = idx.saturating_sub(5);
        for vi in (lo..idx).rev() {
            if is_clause_boundary(&sentence[spans[vi].end..spans[idx].start]) {
                break;
            }
            let verb_surf = &sentence[spans[vi].clone()];
            for cand in deinflect(verb_surf) {
                if cand.pos_mask & pos::VERB == 0 || cand.text.len() < 2 {
                    continue;
                }
                let phrase = format!("{} {}", cand.text, hovered_lower);
                if exists_headword(&phrase) {
                    return Some(PhrasalMatch {
                        lemma: phrase,
                        verb_span: spans[vi].clone(),
                        particle_span: spans[idx].clone(),
                        trace: format!(
                            "phrasal verb: {} … {}",
                            verb_surf,
                            &sentence[spans[idx].clone()]
                        ),
                    });
                }
            }
        }
    }

    // Case B: hovering the verb — look 1..=5 tokens ahead for a separated particle
    // (skip idx+1 contiguous MWE since contiguous MWE scanning already handles `pick up`).
    let verb_cands: Vec<Candidate> = deinflect(&hovered_lower)
        .into_iter()
        .filter(|c| c.pos_mask & pos::VERB != 0 && c.text.len() >= 2)
        .collect();
    if !verb_cands.is_empty() {
        let hi = (idx + 6).min(spans.len());
        for pi in (idx + 2)..hi {
            if is_clause_boundary(&sentence[spans[idx].end..spans[pi].start]) {
                break;
            }
            let part_lower = normalize_apostrophes(&sentence[spans[pi].clone()]).to_lowercase();
            if !PHRASAL_PARTICLES.contains(&part_lower.as_str()) {
                continue;
            }
            for cand in &verb_cands {
                let phrase = format!("{} {}", cand.text, part_lower);
                if exists_headword(&phrase) {
                    return Some(PhrasalMatch {
                        lemma: phrase,
                        verb_span: spans[idx].clone(),
                        particle_span: spans[pi].clone(),
                        trace: format!(
                            "phrasal verb: {} … {}",
                            &sentence[spans[idx].clone()],
                            &sentence[spans[pi].clone()]
                        ),
                    });
                }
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
    fn regular_and_irregular_english_deinflection() {
        assert!(has("carried", "carry"));
        assert!(has("panicked", "panic"));
        assert!(has("stopped", "stop"));
        assert!(has("dying", "die"));
        assert!(has("making", "make"));
        assert!(has("running", "run"));
        assert!(has("knives", "knife"));
        assert!(has("watches", "watch"));
        assert!(has("happier", "happy"));
        assert!(has("biggest", "big"));
        assert!(has("basically", "basic"));
        assert!(has("gently", "gentle"));
        assert!(has("went", "go"));
        assert!(has("saw", "see"));
        assert!(has("understood", "understand"));
        assert!(has("overcame", "overcome"));
        assert!(has("withdrew", "withdraw"));
        assert!(has("forbade", "forbid"));
        assert!(has("children", "child"));
        assert!(has("criteria", "criterion"));
        assert!(has("analyses", "analysis"));
        assert!(has("better", "good"));
        assert!(has("worst", "bad"));
    }

    #[test]
    fn contractions_possessives_and_us_uk_spelling() {
        assert!(has("don’t", "do"));
        assert!(has("won't", "will"));
        assert!(has("children’s", "child"));
        assert!(has("colour", "color"));
        assert!(has("realise", "realize"));
        assert!(has("travelled", "traveled"));
        assert!(has("centre", "center"));
        assert!(has("grey", "gray"));
        assert_eq!(canonical_spelling_key("colour"), "color");
    }

    #[test]
    fn separable_phrasal_verb_matches_bidirectionally() {
        let s = "She picked the heavy wooden box up from the floor.";
        let picked = s.find("picked").unwrap()..s.find("picked").unwrap() + 6;
        let up = s.find(" up ").unwrap() + 1..s.find(" up ").unwrap() + 3;
        let dict = |w: &str| w == "pick up";

        let m1 = find_phrasal_verb(s, picked.clone(), dict).expect("hover verb");
        assert_eq!(m1.lemma, "pick up");
        assert_eq!(m1.verb_span, picked);
        assert_eq!(m1.particle_span, up);

        let m2 = find_phrasal_verb(s, up.clone(), dict).expect("hover particle");
        assert_eq!(m2.lemma, "pick up");
        assert_eq!(m2.verb_span, picked);
        assert_eq!(m2.particle_span, up);
    }
}
