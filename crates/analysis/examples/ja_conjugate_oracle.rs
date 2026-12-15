//! Builds the generated test oracle for the Japanese deinflector: test
//! verbs and adjectives of every class, put through up to two derivations
//! (causative, passive, ている, てしまう, たい, ...) and then every ending of
//! the coverage checklist (spec §3; Yomitan's 57 transforms are a subset).
//! A forward conjugator, written apart from the deinflector, from the same
//! school-grammar tables; Sudachi checks every form it makes.
//!
//! Usage: ja_conjugate_oracle <system_core.dic> <out.tsv>
//! Rows: surface, dictionary form, conjugation type, "" (form), 1, chain,
//! whether Sudachi reads the form back to the dictionary form (y/n).
use hanstat_analysis::japanese::Analyzer;
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum C {
    V1,
    /// 五段, with the dictionary ending's row.
    V5,
    Vk,
    Vs,
    Vz,
    Adj,
}

/// 五段 rows: u, i, a, e, o, て, た.
const ROWS: [[&str; 7]; 9] = [
    ["う", "い", "わ", "え", "お", "って", "った"],
    ["く", "き", "か", "け", "こ", "いて", "いた"],
    ["ぐ", "ぎ", "が", "げ", "ご", "いで", "いだ"],
    ["す", "し", "さ", "せ", "そ", "して", "した"],
    ["つ", "ち", "た", "て", "と", "って", "った"],
    ["ぬ", "に", "な", "ね", "の", "んで", "んだ"],
    ["ぶ", "び", "ば", "べ", "ぼ", "んで", "んだ"],
    ["む", "み", "ま", "め", "も", "んで", "んだ"],
    ["る", "り", "ら", "れ", "ろ", "って", "った"],
];

/// A word being conjugated: its text and class.
#[derive(Clone, Debug)]
struct W {
    text: String,
    c: C,
}

fn row(w: &str) -> [&'static str; 7] {
    let last = w.chars().last().unwrap().to_string();
    *ROWS.iter().find(|r| r[0] == last).expect("godan ending")
}

fn base(w: &W) -> &str {
    let n = w.text.chars().last().map_or(0, char::len_utf8);
    &w.text[..w.text.len() - n]
}

/// Whole-word irregulars of する/来る/ずる: (stem part kept, kind).
fn kuru_stem(w: &W, form: char) -> String {
    // 来る keeps the kanji; くる changes the kana.
    let b = &w.text[..w.text.len() - "くる".len().min(w.text.len())];
    if w.text.ends_with("来る") {
        format!("{}来", &w.text[..w.text.len() - "来る".len()])
    } else {
        format!("{b}{form}")
    }
}

fn honorific(w: &W) -> bool {
    ["なさる", "くださる", "いらっしゃる", "ござる", "おっしゃる"]
        .iter()
        .any(|v| w.text.ends_with(v))
}

/// An adjective's stem before げ, そう, すぎる: ない → なさ.
fn sa_base(w: &W) -> String {
    if w.text.ends_with("ない") {
        format!("{}さ", base(w))
    } else {
        base(w).to_owned()
    }
}

/// 連用形.
fn stem_i(w: &W) -> String {
    match w.c {
        C::V1 => base(w).into(),
        C::V5 if honorific(w) => format!("{}い", base(w)),
        C::V5 => format!("{}{}", base(w), row(&w.text)[1]),
        C::Vk => kuru_stem(w, 'き'),
        C::Vs => format!("{}し", &w.text[..w.text.len() - "する".len()]),
        C::Vz => format!("{}じ", &w.text[..w.text.len() - "ずる".len()]),
        C::Adj => base(w).into(),
    }
}

/// 未然形 before ない.
fn stem_a(w: &W) -> String {
    match w.c {
        C::V1 => base(w).into(),
        C::V5 => format!("{}{}", base(w), row(&w.text)[2]),
        C::Vk => kuru_stem(w, 'こ'),
        C::Vs => format!("{}し", &w.text[..w.text.len() - "する".len()]),
        C::Vz => format!("{}じ", &w.text[..w.text.len() - "ずる".len()]),
        C::Adj => base(w).into(),
    }
}

/// 未然形 before ず, ぬ, ん, ざる, ねば (する: せ).
fn stem_zu(w: &W) -> String {
    match w.c {
        C::Vs => format!("{}せ", &w.text[..w.text.len() - "する".len()]),
        C::Vz => format!("{}ぜ", &w.text[..w.text.len() - "ずる".len()]),
        _ => stem_a(w),
    }
}

fn te_ta(w: &W, te: bool) -> String {
    let (t, d) = if te { ("て", "で") } else { ("た", "だ") };
    let _ = d;
    match w.c {
        C::V1 | C::Vk | C::Vs | C::Vz => format!("{}{t}", stem_i(w)),
        C::V5 => {
            let b = base(w);
            // 行く, and ていく / でいく built on it: 行って, ていった.
            if w.text.ends_with("行く")
                || w.text == "いく"
                || w.text.ends_with("ていく")
                || w.text.ends_with("でいく")
            {
                format!("{b}っ{t}")
            } else if w.text.ends_with("問う") {
                format!("{b}う{t}")
            } else {
                let r = row(&w.text);
                let f = if te { r[5] } else { r[6] };
                format!("{b}{f}")
            }
        }
        C::Adj => format!("{}{}", base(w), if te { "くて" } else { "かった" }),
    }
}

/// Derivations: a new word and its class.
fn derive(w: &W) -> Vec<(&'static str, W)> {
    let mk = |s: String, c: C| W { text: s, c };
    let mut out = Vec::new();
    if w.c == C::Adj {
        out.push(("-sugiru", mk(format!("{}すぎる", sa_base(w)), C::V1)));
        if !w.text.ends_with("ない") {
            out.push(("-garu", mk(format!("{}がる", base(w)), C::V5)));
        }
        out.push(("negative", mk(format!("{}くない", base(w)), C::Adj)));
        return out;
    }
    let te = te_ta(w, true);
    let de = te.ends_with('で');
    let tstem = &te[..te.len() - "て".len()];
    let a = stem_a(w);
    let i = stem_i(w);
    // Passive, potential, causative.
    match w.c {
        C::V1 => {
            out.push(("passive/potential", mk(format!("{a}られる"), C::V1)));
            out.push(("causative", mk(format!("{a}させる"), C::V1)));
            out.push(("causative passive", mk(format!("{a}させられる"), C::V1)));
            out.push(("potential (ra-less)", mk(format!("{a}れる"), C::V1)));
            out.push(("short causative", mk(format!("{a}さす"), C::V5)));
        }
        C::V5 => {
            let r = row(&w.text);
            out.push(("passive", mk(format!("{a}れる"), C::V1)));
            out.push(("causative", mk(format!("{a}せる"), C::V1)));
            out.push(("causative passive", mk(format!("{a}せられる"), C::V1)));
            if r[0] != "す" {
                out.push(("short causative passive", mk(format!("{a}される"), C::V1)));
            }
            out.push(("short causative", mk(format!("{a}す"), C::V5)));
            out.push(("potential", mk(format!("{}{}る", base(w), r[3]), C::V1)));
        }
        C::Vk => {
            let k = kuru_stem(w, 'こ');
            out.push(("passive/potential", mk(format!("{k}られる"), C::V1)));
            out.push(("causative", mk(format!("{k}させる"), C::V1)));
        }
        C::Vs => {
            let s = &w.text[..w.text.len() - "する".len()];
            out.push(("passive", mk(format!("{s}される"), C::V1)));
            out.push(("causative", mk(format!("{s}させる"), C::V1)));
            out.push(("causative passive", mk(format!("{s}させられる"), C::V1)));
        }
        C::Vz => {
            let s = &w.text[..w.text.len() - "ずる".len()];
            out.push(("passive", mk(format!("{s}じられる"), C::V1)));
        }
        C::Adj => {}
    }
    let (ch, ja) = if de {
        ("じゃ", "で")
    } else {
        ("ちゃ", "て")
    };
    out.push(("-tai", mk(format!("{i}たい"), C::Adj)));
    out.push(("negative", mk(format!("{a}ない"), C::Adj)));
    out.push(("-te iru", mk(format!("{te}いる"), C::V1)));
    out.push(("-te iru (contracted)", mk(format!("{te}る"), C::V1)));
    out.push(("-te shimau", mk(format!("{te}しまう"), C::V5)));
    out.push(("-chau", mk(format!("{tstem}{ch}う"), C::V5)));
    out.push((
        "-chimau",
        mk(
            format!("{tstem}{}まう", if de { "じ" } else { "ち" }),
            C::V5,
        ),
    ));
    out.push(("-te oku", mk(format!("{te}おく"), C::V5)));
    out.push((
        "-toku",
        mk(format!("{tstem}{}く", if de { "ど" } else { "と" }), C::V5),
    ));
    out.push(("-te iku", mk(format!("{te}いく"), C::V5)));
    out.push(("-te kuru", mk(format!("{te}くる"), C::Vk)));
    out.push(("-te oru", mk(format!("{te}おる"), C::V5)));
    out.push(("-sugiru", mk(format!("{i}すぎる"), C::V1)));
    out.push(("-tagaru", mk(format!("{i}たがる"), C::V5)));
    out.push(("-yagaru", mk(format!("{i}やがる"), C::V5)));
    let _ = ja;
    out
}

/// Endings: the forms a word of each class takes.
fn endings(w: &W) -> Vec<(&'static str, String)> {
    let mut out: Vec<(&'static str, String)> = Vec::new();
    let mut p = |l: &'static str, s: String| out.push((l, s));
    if w.c == C::Adj {
        let b = base(w);
        for (l, e) in [
            ("adverbial", "く"),
            ("-te", "くて"),
            ("-te (って)", "くって"),
            ("past", "かった"),
            ("past -tara", "かったら"),
            ("past -tari", "かったり"),
            ("negative", "くない"),
            ("negative past", "くなかった"),
            ("-ba", "ければ"),
            ("-ba (contracted)", "けりゃ"),
            ("volitional", "かろう"),
            ("-sa", "さ"),
            ("attributive (classical)", "き"),
            ("polite negative", "くありません"),
            ("adverbial (Kansai)", "う"),
            ("-te (Kansai)", "うて"),
            ("negative (Kansai)", "うない"),
        ] {
            p(l, format!("{b}{e}"));
        }
        // ない takes さ before げ and そう (なさそう).
        p("-ge", format!("{}げ", sa_base(w)));
        p("-sou", format!("{}そう", sa_base(w)));
        p("-ssu", format!("{}っす", w.text));
        // Slang sound change: すごい → すげぇ, さむい → さみぃ.
        let chars: Vec<char> = b.chars().collect();
        if let Some(&v) = chars.last() {
            let slang = |to: char| {
                format!(
                    "{}{to}ぇ",
                    chars[..chars.len() - 1].iter().collect::<String>()
                )
            };
            match v {
                'ご' => p("slang", slang('げ')),
                'ば' => p("slang", slang('べ')),
                'ま' => p("slang", slang('め')),
                'む' => p(
                    "slang",
                    format!(
                        "{}みぃ",
                        chars[..chars.len() - 1].iter().collect::<String>()
                    ),
                ),
                _ => {}
            }
        }
        return out;
    }
    let i = stem_i(w);
    let a = stem_a(w);
    let z = stem_zu(w);
    let te = te_ta(w, true);
    let ta = te_ta(w, false);
    let de = te.ends_with('で');
    p("continuative", i.clone());
    p("-te", te.clone());
    p("past", ta.clone());
    p("-tara", format!("{ta}ら"));
    p("-tari", format!("{ta}り"));
    p("-tatte", format!("{ta}って"));
    let tstem = &te[..te.len() - "て".len()];
    p(
        "-cha",
        format!("{tstem}{}", if de { "じゃ" } else { "ちゃ" }),
    );
    p("negative", format!("{a}ない"));
    p("negative past", format!("{a}なかった"));
    p("negative -te", format!("{a}なくて"));
    p("negative -naide", format!("{a}ないで"));
    p("negative -ba", format!("{a}なければ"));
    p("-nakya", format!("{a}なきゃ"));
    p("-nakucha", format!("{a}なくちゃ"));
    p("negative (slang)", format!("{a}ねえ"));
    for (l, e) in [
        ("polite", "ます"),
        ("polite past", "ました"),
        ("polite negative", "ません"),
        ("polite negative past", "ませんでした"),
        ("polite volitional", "ましょう"),
        ("polite -te", "まして"),
        ("-nagara", "ながら"),
        ("-sou", "そう"),
        ("-nasai", "なさい"),
        ("-tsutsu", "つつ"),
        ("-ya shinai", "やしない"),
        ("-ya shimasen", "やしません"),
    ] {
        p(l, format!("{i}{e}"));
    }
    for (l, e) in [
        ("-zu", "ず"),
        ("-zuni", "ずに"),
        ("-nu", "ぬ"),
        ("-n", "ん"),
        ("-zaru", "ざる"),
        ("-neba", "ねば"),
        ("-n bakari", "んばかり"),
        ("-n to suru", "んとする"),
    ] {
        p(l, format!("{z}{e}"));
    }
    p("-ssu", format!("{}っす", w.text));
    p("negative imperative", format!("{}な", w.text));
    p("hearsay -sou", format!("{}そう", w.text));
    match w.c {
        C::V1 => {
            p("imperative", format!("{i}ろ"));
            p("imperative (written)", format!("{i}よ"));
            p("volitional", format!("{i}よう"));
            p("volitional (slang)", format!("{i}よっか"));
            p("-ba", format!("{i}れば"));
            p("-ba (contracted)", format!("{i}りゃ"));
            p("-mai", format!("{i}まい"));
            p("-mu", format!("{i}む"));
            p("negative (Kansai)", format!("{i}へん"));
            p("negative imperative (slang)", format!("{i}んな"));
        }
        C::V5 => {
            let r = row(&w.text);
            let b = base(w);
            if honorific(w) {
                p("imperative", format!("{b}い"));
            } else {
                p("imperative", format!("{b}{}", r[3]));
            }
            p("volitional", format!("{b}{}う", r[4]));
            p("volitional (slang)", format!("{b}{}っか", r[4]));
            p("-ba", format!("{b}{}ば", r[3]));
            if matches!(r[1], "き" | "ぎ" | "し" | "に" | "び" | "み" | "り") {
                p("-ba (contracted)", format!("{b}{}ゃ", r[1]));
            }
            p("-mai", format!("{}まい", w.text));
            p("-mu", format!("{a}む"));
            p("negative (Kansai)", format!("{a}へん"));
            if r[0] == "る" {
                p("negative (r→n slang)", format!("{b}んない"));
                p("-nasai (r→n slang)", format!("{b}んなさい"));
            }
            if r[0] == "う" && !w.text.ends_with("問う") {
                p("-te (Kansai)", format!("{b}うて"));
                p("past (Kansai)", format!("{b}うた"));
            }
            if r[0] == "う" {
                p("historical kana", format!("{b}ふ"));
            }
        }
        C::Vk => {
            let k = kuru_stem(w, 'こ');
            p("imperative", format!("{k}い"));
            p("volitional", format!("{k}よう"));
            let kb = kuru_stem(w, 'く');
            p("-ba", format!("{kb}れば"));
        }
        C::Vs => {
            let s = &w.text[..w.text.len() - "する".len()];
            p("imperative", format!("{s}しろ"));
            p("imperative (written)", format!("{s}せよ"));
            p("volitional", format!("{s}しよう"));
            p("-ba", format!("{s}すれば"));
            p("-mai", format!("{s}しまい"));
            p("negative (Kansai)", format!("{s}せえへん"));
        }
        C::Vz => {
            let s = &w.text[..w.text.len() - "ずる".len()];
            p("imperative", format!("{s}じろ"));
            p("volitional", format!("{s}じよう"));
        }
        C::Adj => {}
    }
    out
}

fn ctype(c: C, dict: &str) -> String {
    match c {
        C::V1 => "下一段".into(),
        C::V5 => {
            let r = row(dict)[0];
            let k = match r {
                "う" => "ワア",
                "く" => "カ",
                "ぐ" => "ガ",
                "す" => "サ",
                "つ" => "タ",
                "ぬ" => "ナ",
                "ぶ" => "バ",
                "む" => "マ",
                _ => "ラ",
            };
            format!("五段-{k}行")
        }
        C::Vk => "カ行変格".into(),
        C::Vs => "サ行変格".into(),
        C::Vz => "サ行変格".into(),
        C::Adj => "形容詞".into(),
    }
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let an = Analyzer::load(Path::new(&a[0])).unwrap();
    let words: &[(&str, C)] = &[
        ("食べる", C::V1),
        ("見る", C::V1),
        ("起きる", C::V1),
        ("信じる", C::V1),
        ("書く", C::V5),
        ("泳ぐ", C::V5),
        ("話す", C::V5),
        ("待つ", C::V5),
        ("死ぬ", C::V5),
        ("遊ぶ", C::V5),
        ("読む", C::V5),
        ("帰る", C::V5),
        ("買う", C::V5),
        ("行く", C::V5),
        ("問う", C::V5),
        ("くださる", C::V5),
        ("いらっしゃる", C::V5),
        ("来る", C::Vk),
        ("くる", C::Vk),
        ("する", C::Vs),
        ("信ずる", C::Vz),
        ("高い", C::Adj),
        ("美しい", C::Adj),
        ("すごい", C::Adj),
        ("さむい", C::Adj),
    ];
    // surface → (dict, ctype, chain), first chain kept.
    let mut rows: BTreeMap<(String, String), (String, String)> = BTreeMap::new();
    let mut add = |surface: String, dict: &str, c: C, chain: String| {
        if surface != dict {
            rows.entry((surface, dict.to_owned()))
                .or_insert_with(|| (ctype(c, dict), chain));
        }
    };
    for &(dict, c) in words {
        let w0 = W {
            text: dict.into(),
            c,
        };
        let mut level: Vec<(Vec<&'static str>, W)> = vec![(Vec::new(), w0.clone())];
        for depth in 0..=2 {
            let mut next = Vec::new();
            for (chain, w) in &level {
                if !chain.is_empty() {
                    add(w.text.clone(), dict, c, chain.join(" < "));
                }
                for (l, s) in endings(w) {
                    let mut ch = chain.clone();
                    ch.push(l);
                    add(s, dict, c, ch.join(" < "));
                }
                if depth < 2 {
                    for (l, d) in derive(w) {
                        if chain.contains(&l) {
                            continue;
                        }
                        let mut ch = chain.clone();
                        ch.push(l);
                        next.push((ch, d));
                    }
                }
            }
            level = next;
        }
    }
    let mut out = String::new();
    let (mut agree, mut total) = (0, 0);
    let mut disagree: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for ((surface, dict), (ct, chain)) in &rows {
        total += 1;
        let ok = an
            .tokens(surface)
            .ok()
            .and_then(|t| t.into_iter().next())
            .map(|t| {
                let u = t.mode_b.into_iter().next().unwrap_or(t.unit);
                u.dictionary_form == *dict || u.normalized_form == *dict
            })
            .unwrap_or(false);
        if ok {
            agree += 1;
        } else {
            let last = chain.rsplit(" < ").next().unwrap_or("").to_owned();
            disagree.entry(last).or_default().push(surface.clone());
        }
        out.push_str(&format!(
            "{surface}\t{dict}\t{ct}\t\t1\t{chain}\t{}\n",
            if ok { "y" } else { "n" }
        ));
    }
    std::fs::write(&a[1], out).unwrap();
    eprintln!("{total} forms, Sudachi reads {agree} back to their dictionary form");
    for (l, v) in &disagree {
        eprintln!(
            "  {l}: {} e.g. {}",
            v.len(),
            v.iter().take(4).cloned().collect::<Vec<_>>().join(" ")
        );
    }
}
